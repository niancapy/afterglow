use reqwest::{
    Url,
    blocking::{Client, Response},
    header::ACCEPT,
    redirect::Policy,
};
use semver::Version;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use tauri::{AppHandle, Emitter, Manager, State, async_runtime::spawn_blocking};

const CURRENT: &str = env!("CARGO_PKG_VERSION");
const LATEST: &str = "https://api.github.com/repos/niancapy/afterglow/releases/latest";
const MAX_INSTALLER: u64 = 256 * 1024 * 1024;
#[cfg(target_arch = "x86_64")]
const ARCH: &str = "x64";
#[cfg(target_arch = "aarch64")]
const ARCH: &str = "arm64";

type Result<T> = std::result::Result<T, String>;

#[derive(Default)]
pub(crate) struct UpdateRuntime {
    // Serialize checks, downloads and launches without blocking cancellation.
    pending: Mutex<Option<Pending>>,
    cancelled: AtomicBool,
}

struct Pending {
    update: Available,
    downloaded: Option<PathBuf>,
}

#[derive(Serialize)]
#[serde(
    tag = "status",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub(crate) enum UpdateCheckResult {
    UpToDate {
        current_version: &'static str,
    },
    Available {
        current_version: &'static str,
        #[serde(flatten)]
        update: Available,
    },
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Available {
    version: String,
    notes: String,
    published_at: String,
    release_url: String,
    asset_name: String,
    asset_size: u64,
    sha256: String,
    #[serde(skip)]
    url: Url,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DownloadedUpdate {
    version: String,
    asset_name: String,
    file_path: PathBuf,
    sha256: String,
    size: u64,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Progress<'a> {
    version: &'a str,
    downloaded: u64,
    total: Option<u64>,
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    body: Option<String>,
    published_at: Option<String>,
    html_url: String,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    size: u64,
    browser_download_url: String,
}

fn allowed(url: &Url) -> bool {
    if !url.username().is_empty() || url.password().is_some() {
        return false;
    }
    #[cfg(test)]
    if url.scheme() == "http" && url.host_str() == Some("127.0.0.1") {
        return true;
    }
    url.scheme() == "https"
        && url.port().is_none()
        && matches!(
            url.host_str(),
            Some(
                "api.github.com"
                    | "github.com"
                    | "objects.githubusercontent.com"
                    | "release-assets.githubusercontent.com"
                    | "codeload.github.com"
            )
        )
}

fn github_url(raw: &str) -> Result<Url> {
    Url::parse(raw)
        .ok()
        .filter(allowed)
        .ok_or_else(|| "更新地址不受信任".to_owned())
}

fn http_error(error: reqwest::Error) -> String {
    format!("请求更新失败：{}", error.without_url())
}

fn client(timeout: u64) -> Result<Client> {
    let builder = Client::builder()
        .user_agent(concat!("Afterglow/", env!("CARGO_PKG_VERSION")))
        .timeout(Duration::from_secs(timeout))
        .referer(false)
        .redirect(Policy::custom(|attempt| {
            if attempt.previous().len() > 5 || !allowed(attempt.url()) {
                attempt.error("更新重定向超出限制或地址不受信任")
            } else {
                attempt.follow()
            }
        }));
    #[cfg(test)]
    let builder = builder.no_proxy();
    builder.build().map_err(http_error)
}

fn response_for(response: reqwest::Result<Response>, limit: u64) -> Result<Response> {
    let response = response.map_err(http_error)?;
    if response.status() != reqwest::StatusCode::OK {
        return Err(format!("请求更新失败：HTTP {}", response.status()));
    }
    if response.content_length().is_some_and(|len| len > limit) {
        return Err("更新信息超过大小限制".into());
    }
    Ok(response)
}

fn metadata(client: &Client, url: Url, limit: u64) -> Result<Vec<u8>> {
    let response = response_for(
        client
            .get(url)
            .header(ACCEPT, "application/vnd.github+json")
            .send(),
        limit,
    )?;
    let mut bytes = Vec::new();
    response
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > limit {
        return Err("更新信息超过大小限制".into());
    }
    Ok(bytes)
}

fn newer_version(tag: &str, current: &str) -> Result<Option<String>> {
    let version = tag.strip_prefix('v').unwrap_or(tag);
    let remote = Version::parse(version).map_err(|_| "发布版本号无效")?;
    let local = Version::parse(current).map_err(|_| "当前版本号无效")?;
    Ok(remote
        .cmp_precedence(&local)
        .is_gt()
        .then(|| version.to_owned()))
}

fn checksum(sums: &[u8], name: &str) -> Result<String> {
    let text = std::str::from_utf8(sums).map_err(|_| "SHA256SUMS.txt 编码无效")?;
    let mut found = None;
    for line in text.lines() {
        let Some((hash, file)) = line.split_once("  ").or_else(|| line.split_once(" *")) else {
            continue;
        };
        if file != name {
            continue;
        }
        if found.is_some()
            || hash.len() != 64
            || !hash
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        {
            return Err("安装包 SHA-256 无效或重复".into());
        }
        found = Some(hash.to_owned());
    }
    found.ok_or_else(|| "SHA256SUMS.txt 缺少安装包校验值".into())
}

impl UpdateRuntime {
    fn check(&self, latest: &str) -> Result<UpdateCheckResult> {
        let mut pending = self.pending.try_lock().map_err(|_| "正在处理更新")?;
        *pending = None;
        let client = client(20)?;
        let bytes = metadata(&client, github_url(latest)?, 2 * 1024 * 1024)?;
        let release: Release =
            serde_json::from_slice(&bytes).map_err(|e| format!("发布信息无效：{e}"))?;
        let up_to_date = UpdateCheckResult::UpToDate {
            current_version: CURRENT,
        };
        if release.draft || release.prerelease {
            return Ok(up_to_date);
        }
        let Some(version) = newer_version(&release.tag_name, CURRENT)? else {
            return Ok(up_to_date);
        };
        let asset_name = format!("Afterglow_{version}_windows_{ARCH}-standard-setup.exe");
        let asset = |name: &str| {
            release
                .assets
                .iter()
                .find(|a| a.name == name)
                .ok_or_else(|| format!("发布中缺少 {name}"))
        };
        let setup = asset(&asset_name)?;
        if !(1..=MAX_INSTALLER).contains(&setup.size) {
            return Err("安装包大小无效或超过 256 MiB".into());
        }
        let url = github_url(&setup.browser_download_url)?;
        github_url(&release.html_url)?;
        let sums = github_url(&asset("SHA256SUMS.txt")?.browser_download_url)?;
        let sha256 = checksum(&metadata(&client, sums, 256 * 1024)?, &asset_name)?;
        let update = Available {
            version,
            notes: release.body.unwrap_or_default(),
            published_at: release.published_at.ok_or("缺少发布时间")?,
            release_url: release.html_url,
            asset_name,
            asset_size: setup.size,
            sha256,
            url,
        };
        *pending = Some(Pending {
            update: update.clone(),
            downloaded: None,
        });
        Ok(UpdateCheckResult::Available {
            current_version: CURRENT,
            update,
        })
    }

    fn download(
        &self,
        version: &str,
        directory: &Path,
        mut emit: impl FnMut(Progress) -> Result<()>,
    ) -> Result<DownloadedUpdate> {
        let mut state = self.pending.try_lock().map_err(|_| "正在处理更新")?;
        let pending = state
            .as_mut()
            .filter(|p| p.update.version == version)
            .ok_or("请重新检查更新")?;
        self.cancelled.store(false, Ordering::Relaxed);
        pending.downloaded = None;
        let update = &pending.update;
        let path = directory.join(&update.asset_name);
        let mut progress = |downloaded| {
            emit(Progress {
                version,
                downloaded,
                total: Some(update.asset_size),
            })
        };
        fs::create_dir_all(directory).map_err(|e| e.to_string())?;
        let cached = match File::open(&path) {
            Ok(file) => update.matches(file, &self.cancelled)?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => false,
            Err(e) => return Err(e.to_string()),
        };
        if !cached {
            let part = directory.join(format!("{}.part", update.asset_name));
            match fs::remove_file(&part) {
                Ok(()) => (),
                Err(e) if e.kind() == io::ErrorKind::NotFound => (),
                Err(e) => return Err(e.to_string()),
            }
            let file = File::options()
                .create_new(true)
                .write(true)
                .share_mode(0)
                .open(&part)
                .map_err(|e| e.to_string())?;
            let result = update
                .fetch(file, &self.cancelled, &mut progress)
                .and_then(|()| fs::rename(&part, &path).map_err(|e| e.to_string()));
            if let Err(error) = result {
                fs::remove_file(&part).map_err(|e| format!("{error}，清理临时文件失败：{e}"))?;
                return Err(error);
            }
        }
        progress(update.asset_size)?;
        pending.downloaded = Some(path.clone());
        Ok(DownloadedUpdate {
            version: version.into(),
            asset_name: update.asset_name.clone(),
            file_path: path,
            sha256: update.sha256.clone(),
            size: update.asset_size,
        })
    }

    fn install(&self, version: &str) -> Result<()> {
        let mut state = self.pending.try_lock().map_err(|_| "正在处理更新")?;
        let pending = state
            .as_ref()
            .filter(|p| p.update.version == version)
            .ok_or("请重新检查更新")?;
        let path = pending.downloaded.as_ref().ok_or("请先下载安装包")?;
        // Deny writes and deletion through CreateProcess, including between hashing and spawn.
        let file = File::options()
            .read(true)
            .share_mode(1)
            .open(path)
            .map_err(|e| e.to_string())?;
        if !pending.update.matches(&file, &AtomicBool::new(false))? {
            return Err("安装包 SHA-256 已变化，请重新下载".into());
        }
        Command::new(path)
            .args(["/UPDATE", "/P", "/R"])
            .spawn()
            .map_err(|e| format!("启动安装程序失败：{e}"))?;
        *state = None;
        Ok(())
    }
}

fn check_cancelled(cancelled: &AtomicBool) -> Result<()> {
    if cancelled.load(Ordering::Relaxed) {
        return Err("cancelled".into());
    }
    Ok(())
}

impl Available {
    fn matches(&self, file: impl Read, cancelled: &AtomicBool) -> Result<bool> {
        let digest = self.hash_stream(file, cancelled, |_, _| Ok(()))?;
        Ok(digest.as_ref() == Some(&self.sha256))
    }

    fn hash_stream(
        &self,
        mut input: impl Read,
        cancelled: &AtomicBool,
        mut consume: impl FnMut(&[u8], u64) -> Result<()>,
    ) -> Result<Option<String>> {
        let mut hash = Sha256::new();
        let mut size = 0;
        let mut buffer = [0; 64 * 1024];
        loop {
            check_cancelled(cancelled)?;
            let read = input.read(&mut buffer);
            check_cancelled(cancelled)?;
            let len = read.map_err(|e| e.to_string())?;
            if len == 0 {
                break;
            }
            size += len as u64;
            if size > self.asset_size {
                return Ok(None);
            }
            consume(&buffer[..len], size)?;
            hash.update(&buffer[..len]);
        }
        Ok((size == self.asset_size).then(|| {
            hash.finalize()
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect()
        }))
    }

    fn fetch(
        &self,
        mut file: File,
        cancelled: &AtomicBool,
        progress: &mut impl FnMut(u64) -> Result<()>,
    ) -> Result<()> {
        let response = client(60)?.get(self.url.clone()).send();
        check_cancelled(cancelled)?;
        let response = response_for(response, self.asset_size)?;
        let mut last = None;
        let digest = self.hash_stream(response, cancelled, |chunk, size| {
            file.write_all(chunk).map_err(|e| e.to_string())?;
            if size < self.asset_size
                && last.is_none_or(|time: Instant| time.elapsed() >= Duration::from_millis(100))
            {
                progress(size)?;
                last = Some(Instant::now());
            }
            Ok(())
        })?;
        file.sync_all().map_err(|e| e.to_string())?;
        check_cancelled(cancelled)?;
        if digest.as_ref() != Some(&self.sha256) {
            return Err("安装包大小或 SHA-256 校验失败".into());
        }
        Ok(())
    }
}

#[tauri::command]
pub(crate) async fn check_app_update(app: AppHandle) -> Result<UpdateCheckResult> {
    spawn_blocking(move || app.state::<UpdateRuntime>().check(LATEST))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn download_app_update(
    app: AppHandle,
    version: String,
) -> Result<DownloadedUpdate> {
    spawn_blocking(move || {
        let directory = std::env::temp_dir().join("afterglow-updates");
        app.state::<UpdateRuntime>()
            .download(&version, &directory, |event| {
                app.emit("afterglow-update-progress", event)
                    .map_err(|e| e.to_string())
            })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) fn cancel_app_update_download(runtime: State<UpdateRuntime>) -> Result<()> {
    runtime.cancelled.store(true, Ordering::Relaxed);
    Ok(())
}

#[tauri::command]
pub(crate) async fn install_app_update(app: AppHandle, version: String) -> Result<()> {
    spawn_blocking(move || {
        app.state::<UpdateRuntime>().install(&version)?;
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(200));
            app.exit(0);
        });
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use tiny_http::{Header, Response, Server};

    const HASH: &str = "b44ffb72fcc259676bd80495fef1b44b808ca8f1ffe1b1706a4d7911b0e31f11";

    #[test]
    fn main_window_can_listen_and_unlisten_but_not_emit_update_progress() {
        let app = tauri::test::mock_builder()
            .build(tauri::generate_context!())
            .unwrap();
        let window = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
            .build()
            .unwrap();
        let invoke = |command: &str, body| {
            tauri::test::get_ipc_response(
                &window,
                tauri::webview::InvokeRequest {
                    cmd: format!("plugin:event|{command}"),
                    callback: tauri::ipc::CallbackFn(0),
                    error: tauri::ipc::CallbackFn(1),
                    url: "http://tauri.localhost".parse().unwrap(),
                    body: tauri::ipc::InvokeBody::Json(body),
                    headers: Default::default(),
                    invoke_key: tauri::test::INVOKE_KEY.into(),
                },
            )
        };
        let event = "afterglow-update-progress";
        let id = invoke(
            "listen",
            json!({"event":event,"target":{"kind":"Any"},"handler":2}),
        )
        .unwrap()
        .deserialize::<u32>()
        .unwrap();
        invoke("unlisten", json!({"event":event,"eventId":id})).unwrap();
        let error = invoke("emit", json!({"event":event,"payload":null}))
            .err()
            .unwrap();
        assert!(error.as_str().unwrap().contains("not allowed"));
    }

    #[test]
    fn semver_uses_numeric_precedence_and_ignores_build_metadata() {
        for (tag, current, expected) in [
            ("v0.4.2", "0.4.1", Some("0.4.2")),
            ("0.4.10", "0.4.9", Some("0.4.10")),
            ("0.4.1", "0.4.1", None),
            ("0.4.1+2", "0.4.1+1", None),
            ("v0.3.99", "0.4.1", None),
            ("v1.0.0-rc.1", "1.0.0", None),
            ("v1.0.0", "1.0.0-rc.1", Some("1.0.0")),
        ] {
            assert_eq!(newer_version(tag, current).unwrap().as_deref(), expected);
        }
        for tag in ["0.4", "v0.04.2", "vv0.4.2", "1.0.0/evil", "0.4.2-01"] {
            assert_eq!(newer_version(tag, "0.4.1").unwrap_err(), "发布版本号无效");
        }
    }

    #[test]
    fn checksums_require_one_exact_filename_and_lowercase_hex() {
        for separator in ["  ", " *"] {
            let sums = format!("{HASH}  other.exe\r\n{HASH}{separator}app.exe\r\n");
            assert_eq!(checksum(sums.as_bytes(), "app.exe").unwrap(), HASH);
        }
        for invalid in [
            "abcd",
            &"x".repeat(64),
            &HASH.to_uppercase(),
            &"a".repeat(65),
        ] {
            assert_eq!(
                checksum(format!("{invalid}  app.exe").as_bytes(), "app.exe").unwrap_err(),
                "安装包 SHA-256 无效或重复"
            );
        }
        assert_eq!(
            checksum(format!("{HASH}  app.exe.sig").as_bytes(), "app.exe").unwrap_err(),
            "SHA256SUMS.txt 缺少安装包校验值"
        );
        assert_eq!(
            checksum(
                format!("{HASH}  app.exe\n{HASH} *app.exe").as_bytes(),
                "app.exe"
            )
            .unwrap_err(),
            "安装包 SHA-256 无效或重复"
        );
    }

    #[test]
    fn urls_require_https_and_exact_github_hosts_without_credentials() {
        for host in [
            "api.github.com",
            "github.com",
            "objects.githubusercontent.com",
            "release-assets.githubusercontent.com",
            "codeload.github.com",
        ] {
            github_url(&format!("https://{host}/path?query")).unwrap();
        }
        for url in [
            "http://github.com/",
            "https://github.com.invalid/",
            "https://user@github.com/",
            "https://:pwd@github.com/",
            "https://github.com:8443/",
            "https://example.com/",
        ] {
            assert_eq!(github_url(url).unwrap_err(), "更新地址不受信任");
        }
    }

    #[test]
    fn redirects_are_checked_each_time_and_metadata_is_bounded() {
        let server = Server::http("127.0.0.1:0").unwrap();
        let base = format!("http://{}", server.server_addr());
        let handle = thread::spawn(move || {
            for request in server.incoming_requests() {
                let last = request.url() == "/bad";
                let target = match request.url() {
                    "/end" => {
                        request.respond(Response::from_string("hello")).unwrap();
                        continue;
                    }
                    "/bad" => "http://localhost:1/blocked".to_string(),
                    "/loop" => "/loop".to_string(),
                    "/1" => "/end".to_string(),
                    path => format!("/{}", path[1..].parse::<u32>().unwrap() - 1),
                };
                request
                    .respond(
                        Response::empty(302)
                            .with_header(Header::from_bytes("Location", target).unwrap()),
                    )
                    .unwrap();
                if last {
                    break;
                }
            }
        });
        let client = client(20).unwrap();
        let url = |path: &str| github_url(&format!("{base}/{path}")).unwrap();
        assert_eq!(metadata(&client, url("5"), 5).unwrap(), b"hello");
        assert_eq!(
            metadata(&client, url("end"), 4).unwrap_err(),
            "更新信息超过大小限制"
        );
        for path in ["loop", "bad"] {
            assert!(client.get(url(path)).send().unwrap_err().is_redirect());
        }
        handle.join().unwrap();
    }

    #[test]
    fn check_skips_old_and_unpublished_releases_and_rejects_oversized_packages() {
        let server = Server::http("127.0.0.1:0").unwrap();
        let base = format!("http://{}", server.server_addr());
        let handle = thread::spawn(move || {
            for (tag, draft, prerelease) in [
                ("v0.0.1", false, false),
                ("v99.1.2", true, false),
                ("v99.1.2", false, true),
                ("v99.1.2", false, false),
            ] {
                let release = json!({
                    "tag_name":tag, "draft":draft, "prerelease":prerelease,
                    "html_url":"https://github.com/niancapy/afterglow/releases",
                    "assets":[{
                        "name":format!("Afterglow_99.1.2_windows_{ARCH}-standard-setup.exe"),
                        "size":268435457, "browser_download_url":"https://github.com/setup"
                    }]
                });
                server
                    .recv()
                    .unwrap()
                    .respond(Response::from_string(release.to_string()))
                    .unwrap();
            }
        });
        let runtime = UpdateRuntime::default();
        for _ in 0..3 {
            assert_eq!(
                serde_json::to_value(runtime.check(&base).unwrap()).unwrap(),
                json!({"status":"up-to-date", "currentVersion": CURRENT})
            );
        }
        assert_eq!(
            runtime.check(&base).err().unwrap(),
            "安装包大小无效或超过 256 MiB"
        );
        handle.join().unwrap();
    }

    #[test]
    fn release_download_reuse_cancel_and_tampering() {
        let app = tauri::test::mock_app();
        app.manage(UpdateRuntime::default());
        let runtime = app.state::<UpdateRuntime>();
        let directory = tempfile::tempdir().unwrap();
        let dir = directory.path();
        let server = Server::http("127.0.0.1:0").unwrap();
        let base = format!("http://{}", server.server_addr());
        #[cfg(target_arch = "x86_64")]
        let name = "Afterglow_99.1.2_windows_x64-standard-setup.exe";
        #[cfg(target_arch = "aarch64")]
        let name = "Afterglow_99.1.2_windows_arm64-standard-setup.exe";
        let release = json!({
            "tag_name": "v99.1.2", "draft": false, "prerelease": false, "body":"# 改动\r\n内容\n",
            "published_at":"2026-12-25T00:00:00Z", "html_url":format!("{base}/tag/v99.1.2"),
            "assets":[
                {"name": "other.exe", "size": 7, "browser_download_url":format!("{base}/other")},
                {"name":name, "size":131072, "browser_download_url":format!("{base}/setup")},
                {"name":"SHA256SUMS.txt", "size":128, "browser_download_url":format!("{base}/sums")}
            ]
        });
        let handle = thread::spawn(move || {
            let request = server.recv().unwrap();
            assert_eq!(request.url(), "/latest");
            let header = |key: &'static str| {
                request
                    .headers()
                    .iter()
                    .find(|h| h.field.equiv(key))
                    .unwrap()
                    .value
                    .as_str()
            };
            assert_eq!(header("User-Agent"), format!("Afterglow/{CURRENT}"));
            assert_eq!(header("Accept"), "application/vnd.github+json");
            request
                .respond(Response::from_string(release.to_string()))
                .unwrap();
            let request = server.recv().unwrap();
            assert_eq!(request.url(), "/sums");
            request
                .respond(Response::from_string(format!("{HASH}  {name}\r\n")))
                .unwrap();
            for byte in [b'a', b'b', b'a'] {
                let request = server.recv().unwrap();
                assert_eq!(request.url(), "/setup");
                request
                    .respond(Response::from_data(vec![byte; 131072]))
                    .unwrap();
            }
        });

        let result = runtime.check(&format!("{base}/latest")).unwrap();
        assert_eq!(
            serde_json::to_value(result).unwrap(),
            json!({
                "status":"available", "currentVersion": CURRENT, "version":"99.1.2", "notes":"# 改动\r\n内容\n",
                "publishedAt":"2026-12-25T00:00:00Z", "releaseUrl":format!("{base}/tag/v99.1.2"),
                "assetName":name,"assetSize":131072,"sha256":HASH
            })
        );
        let path = dir.join(name);
        let part = dir.join(format!("{name}.part"));
        assert_eq!(
            runtime.download("99.1.3", dir, |_| Ok(())).unwrap_err(),
            "请重新检查更新"
        );
        assert_eq!(runtime.install("99.1.2").unwrap_err(), "请先下载安装包");
        fs::write(&part, b"stale").unwrap();
        fs::write(&path, b"invalid").unwrap();
        for cached in [false, true] {
            let mut events = Vec::new();
            let download = runtime
                .download("99.1.2", dir, |event| {
                    events.push(serde_json::to_value(event).unwrap());
                    Ok(())
                })
                .unwrap();
            assert_eq!(
                serde_json::to_value(download).unwrap(),
                json!({
                    "version":"99.1.2", "assetName":name, "filePath":path, "sha256":HASH,"size":131072
                })
            );
            assert_eq!(events.len() == 1, cached);
            assert_eq!(
                events.last().unwrap(),
                &json!({"version":"99.1.2","downloaded":131072,"total":131072})
            );
            assert_eq!(fs::read(&path).unwrap(), vec![b'a'; 131072]);
            assert!(!part.exists());
        }
        fs::write(&path, vec![b'b'; 131072]).unwrap();
        assert_eq!(runtime.install("99.1.3").unwrap_err(), "请重新检查更新");
        assert_eq!(
            runtime.install("99.1.2").unwrap_err(),
            "安装包 SHA-256 已变化，请重新下载"
        );
        fs::remove_file(&path).unwrap();
        assert_eq!(
            runtime.download("99.1.2", dir, |_| Ok(())).unwrap_err(),
            "安装包大小或 SHA-256 校验失败"
        );
        assert!(!path.exists() && !part.exists());
        let cancelled = runtime.download("99.1.2", dir, |event| {
            assert!(event.downloaded > 0 && event.downloaded < 131072);
            assert_eq!(
                runtime.download("99.1.2", dir, |_| Ok(())).unwrap_err(),
                "正在处理更新"
            );
            cancel_app_update_download(app.state())
        });
        assert_eq!(cancelled.unwrap_err(), "cancelled");
        assert!(!path.exists() && !part.exists());
        assert_eq!(runtime.install("99.1.2").unwrap_err(), "请先下载安装包");
        handle.join().unwrap();
    }
}
