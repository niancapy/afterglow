use super::{Proxy, Url};
use std::{ffi::c_void, net::SocketAddr, ptr::{null, null_mut}};
use windows_sys::Win32::Networking::WinHttp::*;

pub(super) struct Handle(*mut c_void);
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

pub(super) fn open(proxy: Proxy) -> Result<Handle, String> {
    unsafe {
        let (mode, proxy) = route(proxy)?;
        let address = proxy.as_ref().map_or(null(), |address| address.as_ptr());
        let agent = concat!("Afterglow/", env!("CARGO_PKG_VERSION"), " (Windows desktop; local collection)");
        let session = Handle::new(WinHttpOpen(wide(agent).as_ptr(), mode, address, null(), 0))?;
        checked(WinHttpSetTimeouts(session.0, 5000, 5000, 5000, 8000))?;
        Ok(session)
    }
}

// WinHTTP 要求先关闭请求句柄，再释放它所属的连接。
pub(super) struct Response {
    request: Handle,
    _connection: Handle,
}

pub(super) fn send(session: &Handle, url: &Url, body: Option<&[u8]>, referer: Option<&str>, accept: &str, private_headers: Option<&str>) -> Result<(u32, Response), String> {
    unsafe {
        let connection = Handle::new(WinHttpConnect(session.0, wide(url.host_str().unwrap()).as_ptr(), 443, 0))?;
        let path = match url.query() { Some(query) => format!("{}?{query}", url.path()), None => url.path().into() };
        let method = if body.is_some() { "POST" } else { "GET" };
        let referer_wide = referer.map(wide);
        let request = Handle::new(WinHttpOpenRequest(connection.0, wide(method).as_ptr(), wide(&path).as_ptr(), null(), referer_wide.as_ref().map_or(null(), |value| value.as_ptr()), null(), WINHTTP_FLAG_SECURE))?;
        let flags = WINHTTP_DISABLE_REDIRECTS | WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_AUTHENTICATION;
        checked(WinHttpSetOption(request.0, WINHTTP_OPTION_DISABLE_FEATURE, (&flags as *const u32).cast(), 4))?;
        let headers = match private_headers {
            Some(headers) => wide(headers),
            None if body.is_some() => wide("Content-Type: application/json\r\nAccept: application/json"),
            None => wide(&format!("Accept: {accept}")),
        };
        let data = body.unwrap_or_default();
        checked(WinHttpSendRequest(request.0, headers.as_ptr(), (headers.len()-1) as u32, data.as_ptr().cast(), data.len() as u32, data.len() as u32, 0))?;
        checked(WinHttpReceiveResponse(request.0, null_mut()))?;
        let mut status = 0u32;
        checked(WinHttpQueryHeaders(request.0, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, null(), (&mut status as *mut u32).cast(), &mut 4, null_mut()))?;
        Ok((status, Response { request, _connection: connection }))
    }
}

impl Response {
    pub(super) fn location(&self) -> Result<String, String> {
        let mut location = [0u16; 4096];
        let mut size = std::mem::size_of_val(&location) as u32;
        unsafe {
            checked(WinHttpQueryHeaders(self.request.0, WINHTTP_QUERY_LOCATION, null(), location.as_mut_ptr().cast(), &mut size, null_mut()))?;
        }
        String::from_utf16(&location[..size as usize / 2]).map_err(|_| "重定向地址无效".into())
    }

    pub(super) fn retry_after(&self) -> Option<String> {
        let mut buffer = [0u16; 64];
        let mut size = std::mem::size_of_val(&buffer) as u32;
        let ok = unsafe { WinHttpQueryHeaders(self.request.0, WINHTTP_QUERY_RETRY_AFTER, null(), buffer.as_mut_ptr().cast(), &mut size, null_mut()) };
        (ok != 0).then(|| String::from_utf16_lossy(&buffer[..size as usize / 2]))
    }

    pub(super) fn read(&mut self, buffer: &mut [u8]) -> Result<usize, String> {
        let mut count = 0;
        unsafe {
            checked(WinHttpReadData(self.request.0, buffer.as_mut_ptr().cast(), buffer.len() as u32, &mut count))?;
        }
        Ok(count as usize)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_modes_select_direct_or_the_exact_endpoint() {
        assert_eq!(route(Proxy::Direct).unwrap(), (WINHTTP_ACCESS_TYPE_NO_PROXY, None));
        let proxy = Proxy::Custom { ip: "::1".parse().unwrap(), port: 7890u16.try_into().unwrap() };
        assert_eq!(route(proxy).unwrap(), (WINHTTP_ACCESS_TYPE_NAMED_PROXY, Some(wide("[::1]:7890"))));
        if development_proxy().unwrap().is_none() {
            assert_eq!(route(Proxy::System).unwrap(), (WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, None));
        }
    }
}
