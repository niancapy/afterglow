use crate::settings::Proxy;
use std::{ffi::c_void, net::SocketAddr, ptr::{null, null_mut}, time::{Duration, Instant}};
use tauri::Url;
use windows_sys::Win32::Networking::WinHttp::*;

pub(super) const IGDB_UNAUTHORIZED: &str = "IGDB 鉴权失败（HTTP 401），请在「设置 → 数据源管理 → IGDB 齿轮」核对 Twitch 凭据";

pub(super) fn authorized(source: &str, url: &Url, image: bool) -> bool {
    url.scheme() == "https" && url.username().is_empty() && url.password().is_none()
        && url.port_or_known_default() == Some(443)
        && match (source, image, url.host_str()) {
            ("steam", false, Some("store.steampowered.com")) => matches!(url.path(), "/api/storesearch/" | "/api/appdetails" | "/api/featured/"),
            ("igdb", false, Some("id.twitch.tv")) => url.path() == "/oauth2/token" && url.query().is_none(),
            ("igdb", false, Some("api.igdb.com")) => url.path() == "/v4/games" && url.query().is_none(),
            (source, true, Some(host)) if let Some(package) = super::games::package(source) => package.cover_hosts.contains(&host),
            ("imdb", false, Some("v3.sg.media-imdb.com")) => url.query().is_none() && url.fragment().is_none()
                && url.path().strip_suffix(".json").is_some_and(|path| {
                    path.strip_prefix("/suggestion/titles/x/").is_some_and(|key| !matches!(key, "" | "." | "..") && !key.contains('/'))
                        || path.strip_prefix("/suggestion/titles/t/").is_some_and(super::imdb::valid_id)
                }),
            ("imdb", true, Some("m.media-amazon.com")) => true,
            ("weread", false, Some("weread.qq.com")) => url.path() == "/web/search/global"
                || url.path().strip_prefix("/web/reader/").is_some_and(|key| !key.is_empty() && key.bytes().all(|byte| byte.is_ascii_alphanumeric())),
            ("weread", true, Some("cdn.weread.qq.com" | "wfqqreader-1252317822.image.myqcloud.com")) |
            ("qidian", true, Some("bookcover.yuewen.com")) |
            ("bangumi", false, Some("api.bgm.tv")) | ("bangumi", true, Some("lain.bgm.tv")) |
            ("douban", false, Some("m.douban.com")) |
            ("douban", true, Some("img2.doubanio.com" | "img3.doubanio.com" | "img9.doubanio.com" | "qnmob3-sign.doubanio.com")) => true,
            ("qidian", false, Some("m.qidian.com")) => url.fragment().is_none() && (
                url.path().strip_prefix("/soushu/").and_then(|rest| rest.strip_suffix(".html"))
                    .is_some_and(|key| !matches!(key, "" | "." | "..") && !key.contains('/'))
                    && url.query().is_none_or(|query| query.strip_prefix("pageNum=").is_some_and(super::qidian::valid_id))
                || url.query().is_none()
                    && url.path().strip_prefix("/book/").and_then(|rest| rest.strip_suffix('/')).is_some_and(super::qidian::valid_id)
            ),
            _ => false,
        }
}

struct Handle(*mut c_void);
impl Drop for Handle { fn drop(&mut self) { unsafe { WinHttpCloseHandle(self.0); } } }
impl Handle {
    fn new(raw: *mut c_void) -> Result<Self, String> {
        if raw.is_null() { Err(network_error()) } else { Ok(Self(raw)) }
    }
}
fn network_error() -> String {
    match std::io::Error::last_os_error().raw_os_error().unwrap_or_default() {
        12002 => "请求超时，请重试".into(),
        code => format!("网络请求失败（Windows {code}），请检查网络或代理设置后重试"),
    }
}
fn checked(ok: i32) -> Result<(), String> { if ok == 0 { Err(network_error()) } else { Ok(()) } }
fn wide(value: &str) -> Vec<u16> { value.encode_utf16().chain(Some(0)).collect() }

fn development_proxy() -> Result<Option<Vec<u16>>, String> {
    #[cfg(debug_assertions)]
    if let Some(value) = std::env::var_os("AFTERGLOW_DEV_PROXY_PORT") {
        let port = value.to_str().and_then(|text| text.parse::<std::num::NonZeroU16>().ok()).ok_or("开发代理端口无效")?;
        return Ok(Some(wide(&format!("127.0.0.1:{port}"))));
    }
    Ok(None)
}

fn route(proxy: Proxy) -> Result<(u32, Option<Vec<u16>>), String> {
    Ok(match proxy {
        Proxy::System => match development_proxy()? {
            Some(address) => (WINHTTP_ACCESS_TYPE_NAMED_PROXY, Some(address)),
            None => (WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, None),
        },
        Proxy::Direct => (WINHTTP_ACCESS_TYPE_NO_PROXY, None),
        Proxy::Custom { ip, port } => (WINHTTP_ACCESS_TYPE_NAMED_PROXY, Some(wide(&SocketAddr::new(ip, port.get()).to_string()))),
    })
}

pub(super) fn fetch(source: &str, proxy: Proxy, url: Url, body: Option<&[u8]>, image: bool) -> Result<Vec<u8>, String> {
    let referer = (source == "douban" && image).then_some("https://m.douban.com/");
    request_bytes(source, proxy, url, body, image, referer, None, None)
}

pub(super) fn private_post(proxy: Proxy, url: Url, body: &[u8], headers: &str) -> Result<Vec<u8>, String> {
    request_bytes("igdb", proxy, url, Some(body), false, None, Some(headers), None)
}

pub(super) fn fetch_until(source: &str, proxy: Proxy, url: Url, stop: impl Fn(&[u8]) -> bool) -> Result<Vec<u8>, String> {
    request_bytes(source, proxy, url, None, false, None, None, Some(&stop))
}

pub(super) fn fetch_from_page(proxy: Proxy, url: Url, page: &Url) -> Result<Vec<u8>, String> {
    if !authorized("douban", page, false) || page.path() != "/search/" || page.origin() != url.origin() {
        return Err("豆瓣搜索页面无效".into());
    }
    request_bytes("douban", proxy, url, None, false, Some(page.as_str()), None, None)
}

fn status_error(source: &str, status: u32, retry_after: Option<&str>) -> String {
    let name = super::list_sources().iter().find(|item| item.id == source).map_or("来源", |item| item.name);
    match status {
        400 if source == "douban" => format!("{name}暂不可用（HTTP 400）"),
        401 | 403 | 418 => format!("{name}暂不可用（HTTP {status}）"),
        404 => format!("{name}条目不可用（HTTP 404）"),
        429 => {
            let wait = match retry_after {
                Some(raw) if raw.parse::<u32>().is_ok() => format!("{raw} 秒后重试"),
                Some(raw) if raw.len() == 29 && raw.ends_with(" GMT") && raw.is_ascii() && !raw.contains(char::is_control) => format!("在 {raw} 后重试"),
                _ => "稍后重试".into(),
            };
            format!("{name}请求受限（HTTP 429），请{wait}")
        }
        _ => format!("{name} HTTP {status}，请稍后重试"),
    }
}

fn append_response(result: &mut Vec<u8>, chunk: &[u8], image: bool) -> Result<(), String> {
    let limit = if image { 4 * 1024 * 1024 } else { 2 * 1024 * 1024 };
    if chunk.len() > limit - result.len() {return Err("响应超过大小限制".into());}
    result.extend_from_slice(chunk);
    Ok(())
}

fn request_bytes(source: &str, proxy: Proxy, mut url: Url, mut body: Option<&[u8]>, image: bool, referer: Option<&str>, private_headers: Option<&str>, stop: Option<&dyn Fn(&[u8]) -> bool>) -> Result<Vec<u8>, String> {
    let deadline = Instant::now() + Duration::from_secs(20);
    unsafe {
        let (mode, proxy) = route(proxy)?;
        let address = proxy.as_ref().map_or(null(), |address| address.as_ptr());
        let session = Handle::new(WinHttpOpen(wide("Afterglow/0.1 (Windows desktop; local collection)").as_ptr(), mode, address, null(), 0))?;
        checked(WinHttpSetTimeouts(session.0, 5000, 5000, 5000, 8000))?;
        for _ in 0..5 {
            if !authorized(source, &url, image) { return Err("拒绝未授权的来源站点".into()); }
            if Instant::now() >= deadline { return Err("请求超时，请重试".into()); }
            let connection = Handle::new(WinHttpConnect(session.0, wide(url.host_str().unwrap()).as_ptr(), 443, 0))?;
            let path = match url.query() { Some(query) => format!("{}?{query}", url.path()), None => url.path().into() };
            let method = if body.is_some() { "POST" } else { "GET" };
            let referer_wide = referer.map(wide);
            let request = Handle::new(WinHttpOpenRequest(connection.0, wide(method).as_ptr(), wide(&path).as_ptr(), null(), referer_wide.as_ref().map_or(null(), |value| value.as_ptr()), null(), WINHTTP_FLAG_SECURE))?;
            let flags = WINHTTP_DISABLE_REDIRECTS | WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_AUTHENTICATION;
            checked(WinHttpSetOption(request.0, WINHTTP_OPTION_DISABLE_FEATURE, (&flags as *const u32).cast(), 4))?;
            let html = (source == "douban" && referer.is_none())
                || (source == "weread" && url.path().starts_with("/web/reader/"))
                || (source == "qidian" && !image);
            let headers = wide(private_headers.unwrap_or(if body.is_some() { "Content-Type: application/json\r\nAccept: application/json" } else if image { "Accept: image/jpeg,image/png,image/webp" } else if html { "Accept: text/html" } else { "Accept: application/json" }));
            let data = body.unwrap_or_default();
            checked(WinHttpSendRequest(request.0, headers.as_ptr(), (headers.len()-1) as u32, data.as_ptr().cast(), data.len() as u32, data.len() as u32, 0))?;
            checked(WinHttpReceiveResponse(request.0, null_mut()))?;
            let mut status = 0u32;
            checked(WinHttpQueryHeaders(request.0, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, null(), (&mut status as *mut u32).cast(), &mut 4, null_mut()))?;
            if matches!(status, 301 | 302 | 303 | 307 | 308) {
                if private_headers.is_some() {return Err("已拒绝鉴权请求重定向".into());}
                let mut location = [0u16; 4096];
                let mut size = std::mem::size_of_val(&location) as u32;
                checked(WinHttpQueryHeaders(request.0, WINHTTP_QUERY_LOCATION, null(), location.as_mut_ptr().cast(), &mut size, null_mut()))?;
                let target = String::from_utf16(&location[..(size as usize / 2)]).map_err(|_| "重定向地址无效")?;
                url = url.join(target.trim_end_matches('\0')).map_err(|_| "重定向地址无效")?;
                if source == "douban" && !image && (referer.is_none() && url.path() != "/search/" || !authorized(source, &url, false)) {
                    return Err("豆瓣暂不可用".into());
                }
                if matches!(status, 301..=303) {body = None;}
                continue;
            }
            if !(200..300).contains(&status) {
                if matches!(status, 400 | 401 | 403) && private_headers.is_some() && url.host_str() == Some("id.twitch.tv") {
                    return Err(format!("Twitch 鉴权失败（HTTP {status}），请在「设置 → 数据源管理 → IGDB 齿轮」核对并替换凭据"));
                }
                if status == 401 && private_headers.is_some() && url.host_str() == Some("api.igdb.com") {return Err(IGDB_UNAUTHORIZED.into());}
                let mut buffer = [0u16; 64];
                let mut size = std::mem::size_of_val(&buffer) as u32;
                let retry_after = (status == 429 && private_headers.is_none() && WinHttpQueryHeaders(request.0, WINHTTP_QUERY_RETRY_AFTER, null(), buffer.as_mut_ptr().cast(), &mut size, null_mut()) != 0)
                    .then(|| String::from_utf16_lossy(&buffer[..size as usize / 2]));
                return Err(status_error(source, status, retry_after.as_deref().map(str::trim)));
            }
            let mut result = Vec::new();
            let mut buffer = [0u8; 16384];
            loop {
                if Instant::now() >= deadline { return Err("请求超时，请重试".into()); }
                let mut count = 0;
                checked(WinHttpReadData(request.0, buffer.as_mut_ptr().cast(), buffer.len() as u32, &mut count))?;
                if count == 0 {return Ok(result);}
                append_response(&mut result, &buffer[..count as usize], image)?;
                if stop.is_some_and(|done| done(&result)) { return Ok(result); }
            }
        }
    }
    Err("来源重定向次数超限".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{io::{BufRead, BufReader, Write}, net::TcpListener, thread};

    #[test]
    fn permissions_are_scoped_to_source_and_resource() {
        for (source, image, host, allowed) in [
            ("douban",false,"m.douban.com",true), ("douban",true,"img3.doubanio.com",true),
            ("bangumi",true,"img3.doubanio.com",false), ("douban",false,"api.bgm.tv",false),
            ("douban",false,"img3.doubanio.com",false), ("douban",true,"img3.doubanio.com.invalid",false),
            ("douban",false,"m.douban.com:81",false),
        ] {
            assert_eq!(authorized(source,&Url::parse(&format!("https://{host}/")).unwrap(),image),allowed);
        }
        let mut credentialed = Url::parse("https://img3.doubanio.com/").unwrap();
        credentialed.set_username("sample").unwrap();
        assert!(!authorized("douban", &credentialed, true));
        assert!(status_error("douban",403,None).contains("豆瓣暂不可用"));
        assert!(status_error("douban",429,Some("15")).contains("15 秒后重试"));
        assert!(status_error("douban",429,Some("Wed, 21 Oct 2026 07:28:00 GMT")).contains("07:28:00 GMT"));
    }

    #[test]
    fn reader_page_stops_at_the_metadata_byte_limit() {
        let mut bytes = vec![0; 2 * 1024 * 1024 - 1];
        append_response(&mut bytes, &[0], false).unwrap();
        assert!(append_response(&mut bytes, &[0], false).is_err());
        assert_eq!(bytes.len(), 2 * 1024 * 1024);
    }

    #[test]
    fn weread_confines_reader_pages_and_cover_redirects() {
        for (url, image, allowed) in [
            ("https://weread.qq.com/web/search/global?keyword=test", false, true),
            ("https://weread.qq.com/web/reader/85c3206071658c6e85cdd1c", false, true),
            ("https://weread.qq.com/web/reader/", false, false),
            ("https://weread.qq.com/web/reader/abc/content", false, false),
            ("https://weread.qq.com/web/reader/%2fapi", false, false),
            ("https://weread.qq.com/web/book/info", false, false),
            ("https://cdn.weread.qq.com/a", true, true),
            ("https://wfqqreader-1252317822.image.myqcloud.com/a", true, true),
            ("https://cdn.weread.qq.com/a", false, false),
            ("https://weread.qq.com/web/search/global", true, false),
        ] {
            assert_eq!(authorized("weread", &Url::parse(url).unwrap(), image), allowed, "{url}");
        }
        let cover = Url::parse("https://cdn.weread.qq.com/a").unwrap();
        assert!(!authorized("weread", &cover.join("//external.example/a").unwrap(), true));
    }

    #[test]
    fn imdb_confines_suggestion_endpoints_and_cover_hosts() {
        let metadata = Url::parse("https://v3.sg.media-imdb.com/suggestion/titles/").unwrap();
        for (target, allowed) in [
            ("x/Friends.json", true), ("x/a%2Fb%3Fc%23d.json", true), ("t/tt0108778.json", true),
            ("x/.json", false), ("x/..json", false), ("x/...json", false), ("x/a/b.json", false),
            ("x/Friends.json?q=x", false), ("t/tt0108778.json#extra", false), ("t/nm0001.json", false),
            ("t/tt0.json", false), ("t/tt1/extra.json", false), ("/other/x/Friends.json", false),
            ("//www.imdb.com/title/tt0108778/", false), ("//api.graphql.imdb.com/", false),
            ("//caching.graphql.imdb.com/", false), ("//m.media-amazon.com/images/M/a.jpg", false),
        ] {
            assert_eq!(authorized("imdb", &metadata.join(target).unwrap(), false), allowed, "{target}");
        }
        let cover = Url::parse("https://m.media-amazon.com/images/M/a._V1_UX600_.jpg").unwrap();
        assert!(authorized("imdb", &cover, true));
        for target in ["//v3.sg.media-imdb.com/suggestion/titles/t/tt1.json", "//other.example/a.jpg",
            "//m.media-amazon.com:8443/a.jpg", "http://m.media-amazon.com/a.jpg"] {
            assert!(!authorized("imdb", &cover.join(target).unwrap(), true), "{target}");
        }
        let mut credentialed = cover;
        credentialed.set_username("sample").unwrap();
        assert!(!authorized("imdb", &credentialed, true));
        assert_eq!(status_error("imdb", 403, None), "IMDb暂不可用（HTTP 403）");
    }

    #[test]
    fn qidian_confines_mobile_pages_and_cover_hosts() {
        for (url, image, allowed) in [
            ("https://m.qidian.com/soushu/%E8%AF%A1%E7%A7%98%E4%B9%8B%E4%B8%BB.html", false, true),
            ("https://m.qidian.com/soushu/a%2Fb%3Fc%23d.html?pageNum=2", false, true),
            ("https://m.qidian.com/book/1010868264/", false, true),
            ("https://www.qidian.com/book/1010868264/", false, false),
            ("https://m.qidian.com/majax/search/list?kw=a", false, false),
            ("https://m.qidian.com/soushu/.html", false, false),
            ("https://m.qidian.com/soushu/..html", false, false),
            ("https://m.qidian.com/soushu/...html", false, false),
            ("https://m.qidian.com/soushu/a/b.html", false, false),
            ("https://m.qidian.com/soushu/a.html?pageNum=0", false, false),
            ("https://m.qidian.com/soushu/a.html?other=1", false, false),
            ("https://m.qidian.com/soushu/a.html#frag", false, false),
            ("https://m.qidian.com/book/0/", false, false),
            ("https://m.qidian.com/book/1010868264", false, false),
            ("https://m.qidian.com/book/1010868264/catalog/", false, false),
            ("https://m.qidian.com/book/1010868264/?x=1", false, false),
            ("https://qdfepccdn.qidian.com/error/index.html", false, false),
            ("https://bookcover.yuewen.com/qdbimg/349573/1010868264/180", true, true),
            ("https://bookcover.yuewen.com/qdbimg/349573/1010868264/180", false, false),
            ("https://m.qidian.com/book/1010868264/", true, false),
            ("http://bookcover.yuewen.com/qdbimg/349573/1010868264/180", true, false),
            ("https://bookcover.yuewen.com:8443/qdbimg/349573/1010868264/180", true, false),
        ] {
            assert_eq!(authorized("qidian", &Url::parse(url).unwrap(), image), allowed, "{url}");
        }
        let mut cover = Url::parse("https://bookcover.yuewen.com/qdbimg/349573/1010868264/180").unwrap();
        assert!(!authorized("qidian", &cover.join("//external.example/a").unwrap(), true));
        cover.set_username("sample").unwrap();
        assert!(!authorized("qidian", &cover, true));
        assert_eq!(status_error("qidian", 403, None), "起点中文网暂不可用（HTTP 403）");
    }

    #[test]
    fn explicit_modes_select_direct_or_the_exact_endpoint() {
        assert_eq!(route(Proxy::Direct).unwrap(), (WINHTTP_ACCESS_TYPE_NO_PROXY, None));
        let proxy = Proxy::Custom { ip: "::1".parse().unwrap(), port: 7890u16.try_into().unwrap() };
        assert_eq!(route(proxy).unwrap(), (WINHTTP_ACCESS_TYPE_NAMED_PROXY, Some(wide("[::1]:7890"))));
        if development_proxy().unwrap().is_none() {
            assert_eq!(route(Proxy::System).unwrap(), (WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, None));
        }
    }

    #[test]
    fn rejected_custom_proxy_tunnel_returns_a_network_error() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let endpoint = listener.local_addr().unwrap();
        let proxy = Proxy::Custom { ip: endpoint.ip(), port: endpoint.port().try_into().unwrap() };
        let request = thread::spawn(move || fetch("bangumi", proxy, Url::parse("https://api.bgm.tv/v0/subjects/1").unwrap(), None, false));
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut stream = loop {
            match listener.accept() {
                Ok((stream, _)) => break stream,
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock && Instant::now() < deadline => thread::sleep(Duration::from_millis(10)),
                Err(error) => panic!("自定义代理没有收到连接：{error}"),
            }
        };
        drop(listener);
        stream.set_nonblocking(false).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut line = String::new();
        BufReader::new(&stream).read_line(&mut line).unwrap();
        assert!(line.starts_with("CONNECT api.bgm.tv:443 "));
        stream.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
        drop(stream);
        assert!(request.join().unwrap().is_err());
    }
}
