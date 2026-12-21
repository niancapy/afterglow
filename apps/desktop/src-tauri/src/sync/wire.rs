use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use ring::{aead, pbkdf2, rand::{SecureRandom, SystemRandom}};
use serde_json::Value;
use std::num::NonZeroU32;

pub(super) const ASSET_TOTAL_LIMIT: usize = LIMIT * 4;
pub(super) const MANIFEST_LIMIT: usize = LIMIT * 2;
const ENCRYPTED_VERSION: u32 = 4;
const ENCRYPTION_SALT_BYTES: usize = 16;
const ENCRYPTION_TAG_BYTES: usize = 16;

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

fn inventory(bundle: &Bundle, encryption: Option<&str>) -> Result<(Vec<u8>, Size)> {
    let parts = parts(bundle)?;
    let assets = parts.assets.iter().map(|(name, data)| {
        (name.clone(), data.trim_end_matches('=').len() * 3 / 4)
    }).collect();
    manifest_bytes(&parts.works, assets, encryption)
}

fn manifest_bytes(
    works: &BTreeMap<String, Value>,
    assets: BTreeMap<String, usize>,
    encryption: Option<&str>,
) -> Result<(Vec<u8>, Size)> {
    let manifest = Manifest { works, assets };
    let plain = serde_json::to_vec(&(2, &manifest)).map_err(|_| "同步清单编码失败")?;
    let bytes = encryption.map_or(Ok(plain.clone()), |secret| seal(secret, &plain, b"manifest"))?;
    let measured = size(bytes.len(), &manifest.assets);
    Ok((bytes, measured))
}

pub(super) fn measure(library: &Library, encryption: Option<&str>) -> Result<Size> {
    let bundle = library.export_sync().map_err(|_| "无法计算本机大小，请检查个人库记录和资源文件")?;
    Ok(inventory(&bundle, encryption)?.1)
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Encrypted {
    version: u32,
    salt: String,
    nonce: String,
    digest: String,
    ciphertext: String,
}

fn iterations() -> NonZeroU32 {
    NonZeroU32::new(120_000).unwrap()
}

fn associated_data(context: &[u8]) -> Vec<u8> {
    let mut result = b"afterglow-sync-v4:".to_vec();
    result.extend_from_slice(context);
    result
}

fn key(passphrase: &str, salt: &[u8]) -> Result<aead::LessSafeKey> {
    let mut bytes = [0u8; 32];
    pbkdf2::derive(
        pbkdf2::PBKDF2_HMAC_SHA256,
        iterations(),
        salt,
        passphrase.as_bytes(),
        &mut bytes,
    );
    aead::UnboundKey::new(&aead::AES_256_GCM, &bytes)
        .map(aead::LessSafeKey::new)
        .map_err(|_| "加密密钥初始化失败".into())
}

fn seal(passphrase: &str, plain: &[u8], context: &[u8]) -> Result<Vec<u8>> {
    let random = SystemRandom::new();
    let mut salt = [0u8; ENCRYPTION_SALT_BYTES];
    let mut nonce = [0u8; aead::NONCE_LEN];
    random.fill(&mut salt).map_err(|_| "同步数据加密失败")?;
    random.fill(&mut nonce).map_err(|_| "同步数据加密失败")?;
    let mut body = plain.to_vec();
    let aad = associated_data(context);
    key(passphrase, &salt)?
        .seal_in_place_append_tag(aead::Nonce::assume_unique_for_key(nonce), aead::Aad::from(aad.as_slice()), &mut body)
        .map_err(|_| "同步数据加密失败")?;
    serde_json::to_vec(&Encrypted {
        version: ENCRYPTED_VERSION,
        salt: STANDARD.encode(salt),
        nonce: STANDARD.encode(nonce),
        digest: digest(plain),
        ciphertext: STANDARD.encode(body),
    })
    .map_err(|_| "同步数据加密失败".into())
}

fn open(passphrase: &str, bytes: &[u8], context: &[u8]) -> Result<Vec<u8>> {
    let envelope: Encrypted = serde_json::from_slice(bytes).map_err(|_| "加密同步文件格式无效")?;
    if envelope.version != ENCRYPTED_VERSION {
        return Err("不支持的加密同步文件版本，请升级后重试".into());
    }
    let salt = STANDARD
        .decode(envelope.salt)
        .map_err(|_| "加密同步文件盐值无效")?;
    if salt.len() != ENCRYPTION_SALT_BYTES {
        return Err("加密同步文件盐值无效".into());
    }
    let nonce = STANDARD
        .decode(envelope.nonce)
        .map_err(|_| "加密同步文件随机数无效")?;
    let nonce: [u8; aead::NONCE_LEN] = nonce.try_into().map_err(|_| "加密同步文件随机数无效")?;
    let mut body = STANDARD
        .decode(envelope.ciphertext)
        .map_err(|_| "加密同步文件内容无效")?;
    let aad = associated_data(context);
    let plain = key(passphrase, &salt)?
        .open_in_place(aead::Nonce::assume_unique_for_key(nonce), aead::Aad::from(aad.as_slice()), &mut body)
        .map_err(|_| "数据加密口令错误或同步文件已损坏")?;
    if digest(plain) != envelope.digest {
        return Err("加密同步文件校验失败".into());
    }
    Ok(plain.to_vec())
}

pub(super) fn encrypted(bytes: &[u8]) -> bool {
    serde_json::from_slice::<Encrypted>(bytes)
        .is_ok_and(|envelope| envelope.version == ENCRYPTED_VERSION)
}

pub(super) fn asset_limit(plain_bytes: usize, encrypted: bool) -> usize {
    if !encrypted {
        return plain_bytes;
    }
    let ciphertext = plain_bytes.saturating_add(ENCRYPTION_TAG_BYTES);
    let encoded = ciphertext.saturating_add(2) / 3 * 4;
    encoded.saturating_add(256)
}

pub(super) fn encode(bundle: &Bundle, encryption: Option<&str>) -> Result<Vec<u8>> {
    let (bytes, size) = inventory(bundle, encryption)?;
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

pub(super) fn raw_encrypted(name: &str, content: &str, encryption: Option<&str>) -> Result<Vec<u8>> {
    let bytes = raw(name, content)?;
    encryption.map_or(Ok(bytes.clone()), |secret| seal(secret, &bytes, name.as_bytes()))
}

pub(super) fn decode_asset(
    name: &str,
    bytes: &[u8],
    expected: usize,
    encryption: Option<&str>,
) -> Result<String> {
    let plain = if encrypted(bytes) {
        let secret = encryption.ok_or("远端同步数据已加密，请输入数据加密口令")?;
        open(secret, bytes, name.as_bytes())?
    } else {
        bytes.to_vec()
    };
    verify(name, &plain, expected)?;
    Ok(STANDARD.encode(plain))
}

pub(super) fn validate_encoded(name: &str, content: &str, expected: usize) -> Result<()> {
    let bytes = STANDARD.decode(content).map_err(|_| "本机图片编码无效")?;
    verify(name, &bytes, expected)
}

pub(super) fn decode(
    bytes: &[u8],
    mut read: impl FnMut(&str, usize) -> Result<String>,
    encryption: Option<&str>,
) -> Result<Bundle> {
    if bytes.len() > MANIFEST_LIMIT {
        return Err("远端记录清单或旧版快照超过 64 MiB".into());
    }
    let plain = if encrypted(bytes) {
        let secret = encryption.ok_or("远端同步数据已加密，请输入数据加密口令")?;
        open(secret, bytes, b"manifest")?
    } else {
        bytes.to_vec()
    };
    if plain.len() > MANIFEST_LIMIT {
        return Err("远端记录清单或旧版快照超过 64 MiB".into());
    }
    let (version, _): (u32, serde::de::IgnoredAny) = serde_json::from_slice(&plain).map_err(|_| "远端快照格式无效")?;
    match version {
        1 => serde_json::from_slice::<(u32, Bundle)>(&plain).map(|(_, bundle)| bundle).map_err(|_| "旧版快照格式无效".into()),
        2 => {
            let (_, manifest): (u32, Manifest<BTreeMap<String, Value>>) = serde_json::from_slice(&plain).map_err(|_| "远端同步清单无效")?;
            size(plain.len(), &manifest.assets).check()?;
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
        let measured = inventory(&bundle, None).unwrap().1;
        assert_eq!(measured.asset_bytes, bytes.len());
        assert_eq!(measured.record_bytes, encode(&bundle, None).unwrap().len());
        assert!(measured.record_bytes < 200);
        assert!(measured.check().is_ok());
    }

    #[test]
    fn reads_legacy_inline_images_and_rejects_invalid_objects_before_fetch() {
        let bundle = from_parts(BTreeMap::new(), [(format!("{}.png", digest(b"image")), STANDARD.encode(b"image"))].into()).unwrap();
        let legacy = serde_json::to_vec(&(1, &bundle)).unwrap();
        assert_eq!(decode(&legacy, |_, _| unreachable!(), None).unwrap(), bundle);
        for (name, length, reason) in [("../other.png".into(), 1, "名称"), (format!("{}.png", digest(b"big")), LIMIT + 1, "64 MiB")] {
            let works = parts(&bundle).unwrap().works;
            let bytes = serde_json::to_vec(&(2, Manifest { works, assets: [(name, length)].into() })).unwrap();
            assert!(decode(&bytes, |_, _| unreachable!(), None).unwrap_err().contains(reason));
        }
    }

    #[test]
    fn encrypted_manifest_and_assets_round_trip_with_wrong_passphrase_rejected() {
        let raw = b"encrypted image";
        let name = format!("{}.png", digest(raw));
        let bundle = from_parts(BTreeMap::new(), [(name.clone(), STANDARD.encode(raw))].into()).unwrap();
        let passphrase = Some("correct horse" );
        let manifest = encode(&bundle, passphrase).unwrap();
        let asset = raw_encrypted(&name, bundle.assets().get(&name).unwrap(), passphrase).unwrap();
        assert_ne!(manifest, encode(&bundle, passphrase).unwrap());
        assert_ne!(
            asset,
            raw_encrypted(&name, bundle.assets().get(&name).unwrap(), passphrase).unwrap()
        );
        let restored = decode(&manifest, |asset_name, length| {
            assert_eq!(asset_name, name);
            decode_asset(asset_name, &asset, length, passphrase)
        }, passphrase).unwrap();
        assert_eq!(restored, bundle);
        assert!(decode(&manifest, |_, _| unreachable!(), Some("wrong")).is_err());
    }
}
