use super::{Proxy, Url};
use reqwest::{
    blocking::Client,
    header::{ACCEPT, CONTENT_TYPE, LOCATION, REFERER, RETRY_AFTER},
};
use std::{
    io::Read,
    net::{Ipv6Addr, SocketAddr},
    time::{Duration, Instant},
};

const PROXY_ERROR: &str = "无法读取 Android 系统代理，请检查代理设置后重试";
const NETWORK_ERROR: &str = "网络请求失败，请检查网络或代理设置后重试";
const TIMEOUT: &str = "请求超时，请重试";

fn selected_proxy(kind: &str, address: Option<(String, i32)>) -> Result<Option<String>, String> {
    match (kind, address) {
        ("DIRECT", None) => Ok(None),
        ("HTTP", Some((host, port @ 1..=65535))) => {
            let host = if let Ok(ip) = host.parse::<Ipv6Addr>() {
                format!("[{ip}]")
            } else if host.is_empty()
                || host.contains(['/', '\\', '@', '?', '#', ':'])
                || host.contains(char::is_whitespace)
            {
                return Err(PROXY_ERROR.into());
            } else {
                host
            };
            Ok(Some(format!("http://{host}:{port}")))
        }
        ("SOCKS", _) => Err("当前不支持系统 SOCKS 代理，请选择 HTTP 代理".into()),
        _ => Err(PROXY_ERROR.into()),
    }
}

#[cfg(target_os = "android")]
pub(super) fn system_proxy(url: &Url) -> Result<Option<String>, String> {
    use tauri::tao::platform::android::prelude::{
        JString, JniResult, jni::JavaVM, main_android_context,
    };

    let context = main_android_context().ok_or(PROXY_ERROR)?;
    // Tao 保存的是 Android 进程的 JavaVM，JNIEnv 仅在当前请求线程使用。
    let vm = unsafe { JavaVM::from_raw(context.java_vm.cast()) }.map_err(|_| PROXY_ERROR)?;
    let mut env = vm.attach_current_thread().map_err(|_| PROXY_ERROR)?;
    let selection = env.with_local_frame(32, |env| -> JniResult<_> {
        let selector = env
            .call_static_method(
                "java/net/ProxySelector",
                "getDefault",
                "()Ljava/net/ProxySelector;",
                &[],
            )?
            .l()?;
        let raw = env.new_string(url.as_str())?;
        let uri = env.new_object("java/net/URI", "(Ljava/lang/String;)V", &[(&raw).into()])?;
        let choices = env
            .call_method(
                selector,
                "select",
                "(Ljava/net/URI;)Ljava/util/List;",
                &[(&uri).into()],
            )?
            .l()?;
        // 只采用系统首选路由，代理失败时不得跳到后续的 DIRECT。
        let proxy = env
            .call_method(choices, "get", "(I)Ljava/lang/Object;", &[0.into()])?
            .l()?;
        let kind = env
            .call_method(&proxy, "type", "()Ljava/net/Proxy$Type;", &[])?
            .l()?;
        let name = JString::from(
            env.call_method(kind, "name", "()Ljava/lang/String;", &[])?
                .l()?,
        );
        let name: String = env.get_string(&name)?.into();
        let address = if name == "HTTP" {
            let addr = env
                .call_method(proxy, "address", "()Ljava/net/SocketAddress;", &[])?
                .l()?;
            let host = JString::from(
                env.call_method(&addr, "getHostString", "()Ljava/lang/String;", &[])?
                    .l()?,
            );
            let port = env.call_method(addr, "getPort", "()I", &[])?.i()?;
            let host: String = env.get_string(&host)?.into();
            Some((host, port))
        } else {
            None
        };
        Ok((name, address))
    });
    if selection.is_err() {
        env.exception_clear().map_err(|_| PROXY_ERROR)?;
    }
    let (kind, address) = selection.map_err(|_| PROXY_ERROR)?;
    selected_proxy(&kind, address)
}

pub(super) struct Response(reqwest::blocking::Response);

pub(super) fn send(
    proxy: Proxy,
    url: &Url,
    body: Option<&[u8]>,
    referer: Option<&str>,
    accept: &str,
    deadline: Instant,
    system: impl FnOnce(&Url) -> Result<Option<String>, String>,
) -> Result<(u32, Response), String> {
    let endpoint = match proxy {
        Proxy::System => system(url)?,
        Proxy::Direct => None,
        Proxy::Custom { ip, port } => Some(format!("http://{}", SocketAddr::new(ip, port.get()))),
    };
    let remaining = deadline
        .checked_duration_since(Instant::now())
        .ok_or(TIMEOUT)?;
    let mut client = Client::builder()
        .user_agent(concat!(
            "Afterglow/",
            env!("CARGO_PKG_VERSION"),
            " (Android; local collection)"
        ))
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(5))
        .timeout(remaining);
    if let Some(endpoint) = endpoint {
        client = client.proxy(reqwest::Proxy::all(endpoint).map_err(|_| "HTTP 代理地址无效")?);
    }
    let client = client.build().map_err(|_| NETWORK_ERROR)?;
    let mut request = match body {
        Some(bytes) => client
            .post(url.clone())
            .header(CONTENT_TYPE, "application/json")
            .body(bytes.to_vec()),
        None => client.get(url.clone()),
    };
    if let Some(page) = referer {
        request = request.header(REFERER, page);
    }
    let response = request.header(ACCEPT, accept).send().map_err(|error| {
        if error.is_timeout() {
            TIMEOUT
        } else {
            NETWORK_ERROR
        }
    })?;
    Ok((response.status().as_u16().into(), Response(response)))
}

impl Response {
    pub(super) fn location(&self) -> Result<String, String> {
        self.0
            .headers()
            .get(LOCATION)
            .and_then(|value| value.to_str().ok())
            .filter(|location| !location.is_empty() && location.len() < 4096)
            .map(str::to_owned)
            .ok_or_else(|| "重定向地址无效".into())
    }

    pub(super) fn retry_after(&self) -> Option<String> {
        self.0
            .headers()
            .get(RETRY_AFTER)?
            .to_str()
            .ok()
            .map(str::to_owned)
    }

    pub(super) fn read(&mut self, buffer: &mut [u8]) -> Result<usize, String> {
        self.0.read(buffer).map_err(|error| {
            if error.kind() == std::io::ErrorKind::TimedOut {
                TIMEOUT.into()
            } else {
                NETWORK_ERROR.into()
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_routes_require_an_explicit_proxy_or_direct_decision() {
        assert_eq!(selected_proxy("DIRECT", None).unwrap(), None);
        for (host, expected) in [
            ("proxy.example", "http://proxy.example:8080"),
            ("::1", "http://[::1]:8080"),
        ] {
            assert_eq!(
                selected_proxy("HTTP", Some((host.into(), 8080)))
                    .unwrap()
                    .as_deref(),
                Some(expected)
            );
        }
        assert!(selected_proxy("SOCKS", None).is_err());
        assert!(selected_proxy("HTTP", None).is_err());
        assert!(selected_proxy("HTTP", Some(("proxy.example".into(), 0))).is_err());
        assert!(selected_proxy("HTTP", Some(("host@example".into(), 80))).is_err());
    }

    #[test]
    fn system_lookup_failure_stops_before_transport() {
        let url = Url::parse("https://source.example/next").unwrap();
        let result = send(
            Proxy::System,
            &url,
            None,
            None,
            "application/json",
            Instant::now(),
            |target| {
                assert_eq!(target, &url);
                Err(PROXY_ERROR.into())
            },
        );
        assert_eq!(result.err().as_deref(), Some(PROXY_ERROR));
    }

    #[test]
    fn rejected_system_proxy_never_retries_directly() {
        let destination = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        destination.set_nonblocking(true).unwrap();
        let address = destination.local_addr().unwrap();
        let url = Url::parse(&format!("https://{address}/test")).unwrap();
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let endpoint = format!("http://{}", server.server_addr());
        let timeout = Duration::from_secs(5);
        let proxy = std::thread::spawn(move || {
            let request = server.recv_timeout(timeout).unwrap().unwrap();
            assert_eq!(request.url(), address.to_string());
            request
                .respond(tiny_http::Response::from_data(Vec::new()).with_status_code(403))
                .unwrap();
        });
        let result = send(
            Proxy::System,
            &url,
            None,
            None,
            "application/json",
            Instant::now() + timeout,
            |_| Ok(Some(endpoint)),
        );
        proxy.join().unwrap();
        assert!(result.is_err());
        assert_eq!(
            destination.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
    }

    #[test]
    fn response_preserves_redirect_and_retry_headers_and_streams_the_body() {
        let raw = tauri::http::Response::builder()
            .header(LOCATION, "/next")
            .header(RETRY_AFTER, "15")
            .body("abc")
            .unwrap();
        let mut response = Response(raw.into());
        assert_eq!(response.location().unwrap(), "/next");
        assert_eq!(response.retry_after().as_deref(), Some("15"));
        let mut bytes = [0; 2];
        assert_eq!(response.read(&mut bytes).unwrap(), 2);
        assert_eq!(&bytes, b"ab");
        assert_eq!(response.read(&mut bytes).unwrap(), 1);
        assert_eq!(response.read(&mut bytes).unwrap(), 0);
    }
}
