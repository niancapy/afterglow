use super::*;
use reqwest::{
    Method,
    blocking::{Client, Response},
    header::{ETAG, HeaderMap, IF_MATCH, IF_NONE_MATCH},
};
use std::{cell::{Cell, RefCell}, collections::BTreeSet, io::Read, time::Duration};

pub(super) struct Objects<'a> {
    client: Client,
    base: Url,
    folders: Vec<String>,
    target: &'a Target,
    secret: &'a str,
    encryption: Option<&'a str>,
    cache: Option<PathBuf>,
    tags: RefCell<BTreeMap<String, String>>,
    verified: RefCell<BTreeSet<String>>,
    legacy: RefCell<BTreeSet<String>>,
    manifest_legacy: Cell<bool>,
}

impl<'a> Objects<'a> {
    pub fn new(
        target: &'a Target,
        secret: &'a str,
        encryption: Option<&'a str>,
        proxy: Proxy,
        cache: Option<&Path>,
    ) -> Result<Self> {
        let mut builder = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(60));
        match proxy {
            Proxy::Direct => builder = builder.no_proxy(),
            Proxy::Custom { ip, port } => {
                builder = builder.proxy(
                    reqwest::Proxy::all(format!("http://{}", std::net::SocketAddr::new(ip, port.get())))
                        .map_err(|_| "代理配置错误")?,
                )
            }
            Proxy::System => (),
        }
        let (mut base, prefix) = match target {
            Target::Webdav { url, path, .. } => (endpoint(url)?, path),
            Target::S3 {
                endpoint: address,
                bucket,
                prefix,
                path_style,
                ..
            } => {
                let mut url = endpoint(address)?;
                if *path_style {
                    url.path_segments_mut()
                        .map_err(|_| "端点无效")?
                        .pop_if_empty()
                        .push(bucket);
                } else {
                    let host = format!("{bucket}.{}", url.host_str().ok_or("端点无效")?);
                    url.set_host(Some(&host)).map_err(|_| "桶地址无效")?;
                }
                (url, prefix)
            }
            _ => return Err("后端类型错误".into()),
        };
        base.set_fragment(None);
        let cache = cache.map(|path| path.with_extension("asset-tags"));
        let mut tags = BTreeMap::new();
        if let Some(path) = &cache {
            match fs::read(path) {
                Ok(bytes) => tags = serde_json::from_slice(&bytes).map_err(|_| "同步图片版本缓存损坏")?,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
                Err(_) => return Err("同步图片版本缓存不可读".into()),
            }
        }
        Ok(Self {
            client: builder.build().map_err(|_| "网络或代理初始化失败")?,
            base,
            folders: segments(prefix)?,
            target,
            secret,
            encryption,
            cache,
            tags: RefCell::new(tags),
            verified: RefCell::default(),
            legacy: RefCell::default(),
            manifest_legacy: Cell::new(false),
        })
    }

    fn url(&self, parts: &[String], file: Option<&str>) -> Result<Url> {
        let mut url = self.base.clone();
        url.path_segments_mut()
            .map_err(|_| "端点无效")?
            .pop_if_empty()
            .extend(parts)
            .extend(file);
        Ok(url)
    }

    fn request(&self, method: Method, url: Url, headers: HeaderMap, body: &[u8]) -> Result<Response> {
        let mut request = self.client.request(method.clone(), url.clone());
        match self.target {
            Target::Webdav { username, .. } => {
                request = request.headers(headers);
                if !username.is_empty() {
                    request = request.basic_auth(username, Some(self.secret));
                }
            }
            Target::S3 {
                region,
                access_key_id,
                ..
            } => {
                request = request.headers(s3::signed(
                    method.as_str(),
                    &url,
                    &headers,
                    body,
                    region,
                    access_key_id,
                    self.secret,
                )?)
            }
            _ => unreachable!(),
        }
        request
            .body(body.to_vec())
            .send()
            .map_err(|_| "请求失败，请检查网络、TLS 和代理".into())
    }

    fn object(
        &self,
        method: Method,
        file: &str,
        condition: Option<(&str, &str)>,
        body: &[u8],
    ) -> Result<Response> {
        let mut headers = HeaderMap::new();
        if let Some((key, value)) = condition {
            headers.insert(
                if key == "new" { IF_NONE_MATCH } else { IF_MATCH },
                value.parse().map_err(|_| "远端版本无效")?,
            );
        }
        self.request(method, self.url(&self.folders, Some(file))?, headers, body)
    }

    fn read(&self, file: &str, limit: usize) -> Result<Option<(String, Vec<u8>)>> {
        let response = self.object(Method::GET, file, None, &[])?;
        if response.status().as_u16() == 404 {
            return Ok(None);
        }
        Self::read_response(response, limit).map(Some)
    }

    fn read_response(response: Response, limit: usize) -> Result<(String, Vec<u8>)> {
        http_ok(&response)?;
        let etag = response
            .headers()
            .get(ETAG)
            .and_then(|value| value.to_str().ok())
            .filter(|v| {
                v.len() >= 2 && v.starts_with('"') && v.ends_with('"') && !v[1..v.len() - 1].contains('"')
            })
            .ok_or("服务缺少强 ETag")?
            .to_owned();
        let mut bytes = Vec::new();
        response
            .take(limit as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| "下载中断")?;
        if bytes.len() > limit {
            return Err(format!("远端对象超过预期读取上限 {limit} 字节"));
        }
        Ok((etag, bytes))
    }

    fn save_tags(&self) -> Result<()> {
        if let Some(path) = &self.cache {
            write_record(path, &*self.tags.borrow())?;
        }
        Ok(())
    }

    fn read_asset(&self, name: &str, length: usize, local: Option<&String>) -> Result<Option<String>> {
        let tag = local
            .filter(|_| self.encryption.is_none())
            .and_then(|_| self.tags.borrow().get(name).cloned());
        let condition = tag.as_deref().map(|value| ("new", value));
        let file = format!("afterglow-asset-{name}");
        let response = self.object(Method::GET, &file, condition, &[])?;
        let content = match response.status().as_u16() {
            404 => return Ok(None),
            304 if tag.is_some() => {
                let cached = local.unwrap();
                wire::validate_encoded(name, cached, length)?;
                cached.clone()
            }
            _ => {
                let (tag, bytes) = Self::read_response(
                    response,
                    wire::asset_limit(length, self.encryption.is_some()),
                )?;
                self.tags.borrow_mut().insert(name.to_owned(), tag);
                let content = wire::decode_asset(name, &bytes, length, self.encryption)?;
                if self.encryption.is_some() {
                    if wire::encrypted(&bytes) {
                        self.legacy.borrow_mut().remove(name);
                    } else {
                        self.legacy.borrow_mut().insert(name.to_owned());
                    }
                }
                content
            }
        };
        self.verified.borrow_mut().insert(name.to_owned());
        Ok(Some(content))
    }
}

fn http_ok(response: &Response) -> Result<()> {
    if response.status().is_success() {
        Ok(())
    } else {
        Err(match response.status().as_u16() {
            401 | 403 => "认证失败或目标无权限".into(),
            409 | 412 => "远端已改变，请重新同步".into(),
            code => format!("远端请求失败（HTTP {code}）"),
        })
    }
}

impl Backend for Objects<'_> {
    fn probe(&self) -> Result<()> {
        if matches!(self.target, Target::Webdav { .. }) {
            for depth in 1..=self.folders.len() {
                let response = self.request(
                    Method::from_bytes(b"MKCOL").unwrap(),
                    self.url(&self.folders[..depth], None)?,
                    HeaderMap::new(),
                    &[],
                )?;
                if response.status().as_u16() != 405 {
                    http_ok(&response)?;
                }
            }
        }
        let file = format!(".afterglow-probe-{}", uuid::Uuid::new_v4());
        http_ok(&self.object(Method::PUT, &file, Some(("new", "*")), b"first")?)?;
        let result = (|| {
            let (version, content) = self.read(&file, 16)?.ok_or("无法读取探测对象")?;
            if content != b"first" {
                return Err("探测对象校验失败".into());
            }
            for condition in [("new", "*"), ("match", "\"stale-probe\"")] {
                if self
                    .object(Method::PUT, &file, Some(condition), b"invalid")?
                    .status()
                    .as_u16()
                    != 412
                {
                    return Err("服务未强制执行条件写，已停止发布".into());
                }
            }
            http_ok(&self.object(Method::PUT, &file, Some(("match", &version)), b"second")?)?;
            let (updated, body) = self.read(&file, 16)?.ok_or("探测对象消失")?;
            if updated == version || body != b"second" {
                return Err("服务未正确更新条件版本".into());
            }
            Ok(())
        })();
        let cleanup = self
            .object(Method::DELETE, &file, None, &[])
            .and_then(|response| http_ok(&response));
        result.and(cleanup)
    }

    fn fetch_with(&self, local: &Bundle) -> Result<(Option<String>, Bundle)> {
        self.verified.borrow_mut().clear();
        self.legacy.borrow_mut().clear();
        self.manifest_legacy.set(false);
        let Some((version, head)) = self.read(HEAD, 64)? else {
            return Ok((None, Bundle::default()));
        };
        let hash = std::str::from_utf8(&head).map_err(|_| "同步清单无效")?;
        if hash.len() != 64 || !hash.bytes().all(|c| c.is_ascii_hexdigit()) {
            return Err("同步清单无效".into());
        }
        let (_, bytes) = self
            .read(&format!("afterglow-{hash}.json"), wire::MANIFEST_LIMIT)?
            .ok_or("远端快照缺失")?;
        if digest(&bytes) != hash {
            return Err("快照 SHA-256 不匹配".into());
        }
        self.manifest_legacy
            .set(self.encryption.is_some() && !wire::encrypted(&bytes));
        let local_assets = wire::assets(local)?;
        let bundle = decode(&bytes, |name, length| {
            self.read_asset(name, length, local_assets.get(name))?.ok_or_else(|| "远端快照缺少图片".into())
        }, self.encryption)?;
        self.save_tags()?;
        Ok((Some(version), bundle))
    }

    fn needs_migration(&self) -> bool {
        self.manifest_legacy.get() || !self.legacy.borrow().is_empty()
    }

    fn publish(&self, expected: Option<&str>, bundle: &Bundle) -> Result<String> {
        let bytes = encode(bundle, self.encryption)?;
        for (name, content) in wire::assets(bundle)? {
            if self.verified.borrow().contains(&name) && !self.legacy.borrow().contains(&name) { continue; }
            let plain = wire::raw(&name, &content)?;
            let raw = wire::raw_encrypted(&name, &content, self.encryption)?;
            if self.read_asset(&name, plain.len(), Some(&content))?.is_some()
                && !self.legacy.borrow().contains(&name)
            {
                continue;
            }
            let file = format!("afterglow-asset-{name}");
            let legacy_tag = self
                .legacy
                .borrow()
                .contains(&name)
                .then(|| self.tags.borrow().get(&name).cloned())
                .flatten();
            let condition = legacy_tag.as_deref().map_or(("new", "*"), |tag| ("match", tag));
            let response = self.object(
                Method::PUT,
                &file,
                Some(condition),
                &raw,
            )?;
            if response.status().as_u16() != 412 { http_ok(&response)?; }
            self.read_asset(&name, plain.len(), None)?.ok_or("远端图片写入校验失败")?;
            if self.encryption.is_some() && self.legacy.borrow().contains(&name) {
                return Err("远端图片写入校验失败".into());
            }
        }
        self.save_tags()?;
        let hash = digest(&bytes);
        let file = format!("afterglow-{hash}.json");
        let response = self.object(Method::PUT, &file, Some(("new", "*")), &bytes)?;
        if response.status().as_u16() != 412 {
            http_ok(&response)?;
        }
        if !self
            .read(&file, LIMIT)?
            .is_some_and(|(_, content)| digest(&content) == hash)
        {
            return Err("远端快照写入校验失败".into());
        }
        http_ok(&self.object(
            Method::PUT,
            HEAD,
            Some(expected.map_or(("new", "*"), |version| ("match", version))),
            hash.as_bytes(),
        )?)?;
        let (version, head) = self.read(HEAD, 64)?.ok_or("发布后无法确认版本，请重新预览")?;
        if head != hash.as_bytes() {
            return Err("远端发布后又发生改变，请重新预览".into());
        }
        Ok(version)
    }
}
