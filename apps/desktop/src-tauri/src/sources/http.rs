use crate::settings::Proxy;
use std::time::{Duration, Instant};
use tauri::Url;

#[cfg(any(target_os = "android", test))]
mod android;
#[cfg(windows)]
mod windows;

#[cfg(windows)]
pub(super) const IGDB_UNAUTHORIZED: &str = "IGDB 鉴权失败（HTTP 401），请在「设置 → 数据源管理 → IGDB 齿轮」核对 Twitch 凭据";

pub(super) fn authorized(source: &str, url: &Url, image: bool) -> bool {
    url.scheme() == "https" && url.username().is_empty() && url.password().is_none()
        && url.port_or_known_default() == Some(443)
        && match (source, image, url.host_str()) {
            ("steam", false, Some("store.steampowered.com")) => matches!(url.path(), "/api/storesearch/" | "/api/appdetails" | "/api/featured/"),
            #[cfg(windows)]
            ("igdb", false, Some("id.twitch.tv")) => url.path() == "/oauth2/token" && url.query().is_none(),
            #[cfg(windows)]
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

pub(super) fn fetch(source: &str, proxy: Proxy, url: Url, body: Option<&[u8]>, image: bool) -> Result<Vec<u8>, String> {
    let referer = (source == "douban" && image).then_some("https://m.douban.com/");
    request_bytes(source, proxy, url, body, image, referer, None, None)
}

#[cfg(windows)]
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

fn redirect_target(source: &str, url: &Url, image: bool, referer: Option<&str>, location: &str) -> Result<Url, String> {
    let target = url.join(location.trim_end_matches('\0')).map_err(|_| "重定向地址无效")?;
    let allowed = authorized(source, &target, image);
    if source == "douban" && !image && (referer.is_none() && target.path() != "/search/" || !allowed) {
        return Err("豆瓣暂不可用".into());
    }
    if !allowed {return Err("拒绝未授权的来源站点".into());}
    Ok(target)
}

fn request_bytes(source: &str, proxy: Proxy, mut url: Url, mut body: Option<&[u8]>, image: bool, referer: Option<&str>, private_headers: Option<&str>, stop: Option<&dyn Fn(&[u8]) -> bool>) -> Result<Vec<u8>, String> {
    let deadline = Instant::now() + Duration::from_secs(20);
    if !authorized(source, &url, image) {return Err("拒绝未授权的来源站点".into());}
    #[cfg(windows)]
    let session = windows::open(proxy)?;
    for _ in 0..5 {
        if Instant::now() >= deadline {return Err("请求超时，请重试".into());}
        let html = (source == "douban" && referer.is_none())
            || (source == "weread" && url.path().starts_with("/web/reader/"))
            || (source == "qidian" && !image);
        let accept = if image {"image/jpeg,image/png,image/webp"} else if html {"text/html"} else {"application/json"};
        #[cfg(windows)]
        let (status, mut response) = windows::send(&session, &url, body, referer, accept, private_headers)?;
        #[cfg(target_os = "android")]
        let (status, mut response) = android::send(proxy, &url, body, referer, accept, deadline, android::system_proxy)?;
        if matches!(status, 301 | 302 | 303 | 307 | 308) {
            if private_headers.is_some() {return Err("已拒绝鉴权请求重定向".into());}
            url = redirect_target(source, &url, image, referer, &response.location()?)?;
            if matches!(status, 301..=303) {body = None;}
            continue;
        }
        if !(200..300).contains(&status) {
            #[cfg(windows)]
            if private_headers.is_some() {
                if matches!(status, 400 | 401 | 403) && url.host_str() == Some("id.twitch.tv") {
                    return Err(format!("Twitch 鉴权失败（HTTP {status}），请在「设置 → 数据源管理 → IGDB 齿轮」核对并替换凭据"));
                }
                if status == 401 && url.host_str() == Some("api.igdb.com") {return Err(IGDB_UNAUTHORIZED.into());}
            }
            let retry_after = if status == 429 && private_headers.is_none() {response.retry_after()} else {None};
            return Err(status_error(source, status, retry_after.as_deref().map(str::trim)));
        }
        let mut result = Vec::new();
        let mut buffer = [0u8; 16384];
        loop {
            if Instant::now() >= deadline {return Err("请求超时，请重试".into());}
            let count = response.read(&mut buffer)?;
            if count == 0 {return Ok(result);}
            append_response(&mut result, &buffer[..count], image)?;
            if stop.is_some_and(|done| done(&result)) {return Ok(result);}
        }
    }
    Err("来源重定向次数超限".into())
}

// 用户收藏同步只接受由适配器构造的公开页或固定网关，双端均禁用代理和重定向。
impl crate::external_sync::Remote<'_> {
    pub(crate) fn client() -> Result<reqwest::blocking::Client, String> {
        reqwest::blocking::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .timeout(Duration::from_secs(20))
            .user_agent(concat!("Afterglow/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|_| "无法初始化导入网络连接".into())
    }

    pub(crate) fn request(&self, client: &reqwest::blocking::Client) -> Result<reqwest::blocking::Request, String> {
        use reqwest::header::{ACCEPT, CONTENT_TYPE};
        match self {
            Self::Gateway(key, body) => client
                .post("https://i.weread.qq.com/api/agent/gateway")
                .bearer_auth(key)
                .header(ACCEPT, "application/json")
                .header(CONTENT_TYPE, "application/json")
                .body(body.to_string()),
            Self::Public(page) => client.get(page.url().clone())
                .header(ACCEPT, "text/html, application/rss+xml, application/xml, text/xml"),
        }.build().map_err(|_| "导入请求无效".into())
    }

    pub(crate) fn send(&self, client: &reqwest::blocking::Client) -> Result<Vec<u8>, String> {
        let deadline = Instant::now() + Duration::from_secs(20);
        let response = client.execute(self.request(client)?)
            .map_err(|e| if e.is_timeout() {"导入请求超时"} else {"导入网络请求失败"})?;
        self.read(response, deadline)
    }

    pub(crate) fn read(&self, mut response: reqwest::blocking::Response, deadline: Instant) -> Result<Vec<u8>, String> {
        use std::io::Read;
        let status = u32::from(response.status().as_u16());
        let source = match self {
            Self::Gateway(..) => "weread",
            Self::Public(_) => "douban",
        };
        if !(200..300).contains(&status) {
            let wait = response.headers().get(reqwest::header::RETRY_AFTER)
                .and_then(|v| v.to_str().ok())
                .filter(|s| s.parse::<u32>().is_ok() || valid_http_date(s));
            return Err(match (source, status) {
                ("weread", 401) => "微信读书凭据未通过验证，请在设置中重新配置".into(),
                ("weread", 403) => "微信读书拒绝访问，请核对授权或稍后再试".into(),
                ("douban", 300..=399 | 401 | 403 | 418 | 429) => crate::external_sync::RESTRICTED.into(),
                ("douban", 404) => "地址不可用，请核对豆瓣 ID 和公开范围".into(),
                (_, 300..=399) => "已拒绝导入请求重定向".into(),
                _ => status_error(source, status, wait),
            });
        }
        let mut bytes = Vec::new();
        let mut chunk = [0; 16384];
        loop {
            let n = response.read(&mut chunk).map_err(|_| "读取导入响应失败")?;
            if Instant::now() >= deadline {return Err("导入请求超时".into())}
            if n == 0 {return Ok(bytes)}
            append_response(&mut bytes, &chunk[..n], false)?;
        }
    }
}

fn valid_http_date(raw: &str) -> bool {
    let parts = raw.split(' ').collect::<Vec<_>>();
    raw.len() == 29 && matches!(parts.as_slice(),
        ["Mon,"|"Tue,"|"Wed,"|"Thu,"|"Fri,"|"Sat,"|"Sun,", day,
         "Jan"|"Feb"|"Mar"|"Apr"|"May"|"Jun"|"Jul"|"Aug"|"Sep"|"Oct"|"Nov"|"Dec",
         year, time, "GMT"] if day.len()==2 && year.len()==4 && time.len()==8
            && day.bytes().chain(year.bytes()).all(|b| b.is_ascii_digit())
            && time.bytes().enumerate().all(|(i,b)| if i==2 || i==5 {b==b':'} else {b.is_ascii_digit()}))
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
    fn metadata_and_covers_stop_at_their_byte_limits() {
        for (image, limit) in [(false, 2 * 1024 * 1024), (true, 4 * 1024 * 1024)] {
            let mut bytes = vec![0; limit - 1];
            append_response(&mut bytes, &[0], image).unwrap();
            assert!(append_response(&mut bytes, &[0], image).is_err());
            assert_eq!(bytes.len(), limit);
        }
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
    fn redirects_recheck_source_resource_and_search_page() {
        let cover = Url::parse("https://img2.doubanio.com/a.jpg").unwrap();
        let next = redirect_target("douban", &cover, true, None, "//img3.doubanio.com/b.jpg").unwrap();
        assert!(redirect_target("douban", &next, true, None, "//m.douban.com/search/").is_err());
        let page = Url::parse("https://m.douban.com/search/?q=test").unwrap();
        assert!(redirect_target("douban", &page, false, None, "/login/").is_err());
        assert!(redirect_target("douban", &page, false, None, "?q=next").is_ok());
        assert!(redirect_target("douban", &page, false, Some(page.as_str()), "http://m.douban.com/").is_err());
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
