use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::Value;

pub(super) const ASSET_TOTAL_LIMIT: usize = LIMIT * 4;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Size {
    record_bytes: usize,
    asset_bytes: usize,
    asset_count: usize,
    largest_asset_bytes: usize,
    limit_bytes: usize,
    total_asset_limit_bytes: usize,
}

impl Size {
    pub(super) fn check(&self) -> Result<()> {
        if self.record_bytes > LIMIT {
            return Err(format!("记录清单为 {} 字节，超过 64 MiB 单项限制", self.record_bytes));
        }
        if self.largest_asset_bytes > LIMIT {
            return Err(format!("最大图片为 {} 字节，超过 64 MiB 单项限制", self.largest_asset_bytes));
        }
        if self.asset_bytes > ASSET_TOTAL_LIMIT {
            return Err(format!("图片合计 {} 字节，超过整库内存校验的 256 MiB 限制", self.asset_bytes));
        }
        Ok(())
    }
}

fn size(record_bytes: usize, assets: &BTreeMap<String, usize>) -> Size {
    Size {
        record_bytes,
        asset_bytes: assets.values().fold(0usize, |total, bytes| total.saturating_add(*bytes)),
        asset_count: assets.len(),
        largest_asset_bytes: assets.values().copied().max().unwrap_or(0),
        limit_bytes: LIMIT,
        total_asset_limit_bytes: ASSET_TOTAL_LIMIT,
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest<Works> {
    works: Works,
    assets: BTreeMap<String, usize>,
}

#[derive(Deserialize, Serialize)]
struct BundleParts {
    works: BTreeMap<String, Value>,
    assets: BTreeMap<String, String>,
}

fn parts(bundle: &Bundle) -> Result<BundleParts> {
    serde_json::to_value(bundle)
        .and_then(serde_json::from_value)
        .map_err(|_| "同步收藏格式无效".into())
}

pub(super) fn assets(bundle: &Bundle) -> Result<BTreeMap<String, String>> {
    Ok(parts(bundle)?.assets)
}

pub(super) fn from_parts(works: BTreeMap<String, Value>, assets: BTreeMap<String, String>) -> Result<Bundle> {
    serde_json::from_value(serde_json::json!({ "works": works, "assets": assets }))
        .map_err(|_| "同步收藏格式无效".into())
}

fn inventory(bundle: &Bundle) -> Result<(Vec<u8>, Size)> {
    let parts = parts(bundle)?;
    let assets = parts.assets.iter().map(|(name, data)| {
        (name.clone(), data.trim_end_matches('=').len() * 3 / 4)
    }).collect();
    manifest_bytes(&parts.works, assets)
}

fn manifest_bytes(works: &BTreeMap<String, Value>, assets: BTreeMap<String, usize>) -> Result<(Vec<u8>, Size)> {
    let manifest = Manifest { works, assets };
    let bytes = serde_json::to_vec(&(2, &manifest)).map_err(|_| "同步清单编码失败")?;
    let measured = size(bytes.len(), &manifest.assets);
    Ok((bytes, measured))
}

pub(super) fn measure(library: &Library) -> Result<Size> {
    let bundle = library.export_sync().map_err(|_| "无法计算本机大小，请检查个人库记录和资源文件")?;
    Ok(inventory(&bundle)?.1)
}

pub(super) fn encode(bundle: &Bundle) -> Result<Vec<u8>> {
    let (bytes, size) = inventory(bundle)?;
    size.check()?;
    Ok(bytes)
}

fn asset_hash(name: &str) -> Result<&str> {
    let (hash, extension) = name.split_once('.').ok_or("远端资源名称无效")?;
    if hash.len() != 64 || !hash.bytes().all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        || !matches!(extension, "jpg" | "png" | "webp" | "gif" | "bin") {
        return Err("远端资源名称无效".into());
    }
    Ok(hash)
}

pub(super) fn verify(name: &str, bytes: &[u8], expected: usize) -> Result<()> {
    if bytes.len() != expected || digest(bytes) != asset_hash(name)? {
        return Err("图片大小或 SHA-256 校验失败".into());
    }
    Ok(())
}

pub(super) fn raw(name: &str, content: &str) -> Result<Vec<u8>> {
    let bytes = STANDARD.decode(content).map_err(|_| "本机图片编码无效")?;
    verify(name, &bytes, bytes.len())?;
    Ok(bytes)
}

pub(super) fn decode(bytes: &[u8], mut read: impl FnMut(&str, usize) -> Result<String>) -> Result<Bundle> {
    if bytes.len() > LIMIT {
        return Err("远端记录清单或旧版快照超过 64 MiB".into());
    }
    let (version, _): (u32, serde::de::IgnoredAny) = serde_json::from_slice(bytes).map_err(|_| "远端快照格式无效")?;
    match version {
        1 => serde_json::from_slice::<(u32, Bundle)>(bytes).map(|(_, bundle)| bundle).map_err(|_| "旧版快照格式无效".into()),
        2 => {
            let (_, manifest): (u32, Manifest<BTreeMap<String, Value>>) = serde_json::from_slice(bytes).map_err(|_| "远端同步清单无效")?;
            size(bytes.len(), &manifest.assets).check()?;
            let mut assets = BTreeMap::new();
            for (name, length) in manifest.assets {
                asset_hash(&name)?;
                assets.insert(name.clone(), read(&name, length)?);
            }
            from_parts(manifest.works, assets)
        }
        _ => Err("不支持的快照版本，请升级后重试".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_library_near_old_base64_limit_has_small_manifest_and_exact_estimate() {
        let bytes = vec![71; 48 * 1024 * 1024];
        let name = format!("{}.png", digest(&bytes));
        let bundle = from_parts(BTreeMap::new(), [(name, STANDARD.encode(&bytes))].into()).unwrap();
        let measured = inventory(&bundle).unwrap().1;
        assert_eq!(measured.asset_bytes, bytes.len());
        assert_eq!(measured.record_bytes, encode(&bundle).unwrap().len());
        assert!(measured.record_bytes < 200);
        assert!(measured.check().is_ok());
    }

    #[test]
    fn reads_legacy_inline_images_and_rejects_invalid_objects_before_fetch() {
        let bundle = from_parts(BTreeMap::new(), [(format!("{}.png", digest(b"image")), STANDARD.encode(b"image"))].into()).unwrap();
        let legacy = serde_json::to_vec(&(1, &bundle)).unwrap();
        assert_eq!(decode(&legacy, |_, _| unreachable!()).unwrap(), bundle);
        for (name, length, reason) in [("../other.png".into(), 1, "名称"), (format!("{}.png", digest(b"big")), LIMIT + 1, "64 MiB")] {
            let works = parts(&bundle).unwrap().works;
            let bytes = serde_json::to_vec(&(2, Manifest { works, assets: [(name, length)].into() })).unwrap();
            assert!(decode(&bytes, |_, _| unreachable!()).unwrap_err().contains(reason));
        }
    }
}
