mod git;
mod s3;
#[cfg(test)]
mod tests;
mod webdav;
mod wire;

use crate::settings::{Proxy, SettingsFile};
use afterglow_store::json::{
    Library,
    sync::{Bundle, Conflict, Side},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};
use tauri::{State, Url};

type Result<T> = std::result::Result<T, String>;
const LIMIT: usize = 64 * 1024 * 1024;
const HEAD: &str = "afterglow-v1.head";
fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
use wire::{decode, encode};
trait Backend {
    fn probe(&self) -> Result<()>;
    fn fetch_with(&self, local: &Bundle) -> Result<(Option<String>, Bundle)>;
    fn needs_migration(&self) -> bool { false }
    #[cfg(test)]
    fn fetch(&self) -> Result<(Option<String>, Bundle)> {
        self.fetch_with(&Bundle::default())
    }
    fn publish(&self, expected: Option<&str>, bundle: &Bundle) -> Result<String>;
}

#[derive(Clone, Deserialize, Serialize, PartialEq)]
#[serde(
    tag = "kind",
    rename_all = "lowercase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub(crate) enum Target {
    Git {
        url: String,
        branch: String,
        path: String,
        username: String,
        authenticated: bool,
    },
    Webdav {
        url: String,
        path: String,
        username: String,
    },
    S3 {
        endpoint: String,
        region: String,
        bucket: String,
        prefix: String,
        access_key_id: String,
        path_style: bool,
    },
}

fn segments(path: &str) -> Result<Vec<String>> {
    let mut result = Vec::new();
    for part in path.trim_matches('/').split('/').filter(|part| !part.is_empty()) {
        if matches!(part, "." | "..")
            || part.eq_ignore_ascii_case(".git")
            || part.contains(['%', '\\', ':', '?', '#'])
            || part.chars().any(char::is_control)
        {
            return Err("目标目录无效".into());
        }
        result.push(part.to_owned());
    }
    Ok(result)
}
fn endpoint(address: &str) -> Result<Url> {
    let url = Url::parse(address).map_err(|_| "服务地址无效")?;
    let local_http =
        url.scheme() == "http" && matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
    if !(url.scheme() == "https" || local_http)
        || url.host().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err("请使用不含凭据和查询参数的 HTTPS 地址（回环测试可用 HTTP）".into());
    }
    Ok(url)
}
impl Target {
    fn validate(&self) -> Result<()> {
        match self {
            Self::Git {
                url,
                branch,
                path,
                authenticated,
                ..
            } => {
                let local = crate::user_path(url)?;
                if local.is_absolute() && !url.starts_with(['\\', '/']) {
                    if *authenticated || !local.is_dir() {
                        return Err("本地仓库路径或认证方式无效".into());
                    }
                } else if endpoint(url)?.scheme() != "https" {
                    return Err("Git 远端需要 HTTPS".into());
                }
                if !git2::Reference::is_valid_name(&format!("refs/heads/{branch}")) {
                    return Err("Git 分支名称无效".into());
                }
                segments(path)?;
            }
            Self::Webdav { url, path, .. } => {
                endpoint(url)?;
                segments(path)?;
            }
            Self::S3 {
                endpoint: address,
                bucket,
                region,
                prefix,
                access_key_id,
                ..
            } => {
                endpoint(address)?;
                segments(prefix)?;
                if !(3..=63).contains(&bucket.len())
                    || !bucket.bytes().all(|byte| {
                        byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'-' | b'.')
                    })
                    || region.is_empty()
                    || !region
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
                    || access_key_id.trim().is_empty()
                {
                    return Err("请检查 S3 桶名、区域及 Access Key ID".into());
                }
            }
        }
        Ok(())
    }
    fn needs_secret(&self) -> bool {
        match self {
            Self::Git { authenticated, .. } => *authenticated,
            Self::Webdav { username, .. } => !username.is_empty(),
            Self::S3 { .. } => true,
        }
    }
    fn key(&self) -> String {
        digest(&serde_json::to_vec(self).expect("serializable target"))
    }
    fn backend<'a>(&'a self, secret: &'a str, proxy: Proxy) -> Result<Box<dyn Backend + 'a>> {
        self.backend_with_cache(secret, proxy, None)
    }
    fn backend_with_cache<'a>(&'a self, secret: &'a str, proxy: Proxy, cache: Option<&Path>) -> Result<Box<dyn Backend + 'a>> {
        self.backend_with_encryption(secret, None, proxy, cache)
    }
    fn backend_with_encryption<'a>(
        &'a self,
        secret: &'a str,
        encryption: Option<&'a str>,
        proxy: Proxy,
        cache: Option<&Path>,
    ) -> Result<Box<dyn Backend + 'a>> {
        self.validate()?;
        Ok(match self {
            Self::Git { .. } => Box::new(git::Git::new(self, secret, encryption, proxy, cache)?),
            _ => Box::new(webdav::Objects::new(self, secret, encryption, proxy, cache)?),
        })
    }
}

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Saved {
    enabled: bool,
    target: Option<Target>,
    #[serde(default)]
    encrypted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    credential: Option<String>,
}

#[derive(Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Vault {
    #[serde(default)]
    remote: Option<String>,
    #[serde(default)]
    encryption: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PublicSettings {
    enabled: bool,
    target: Option<Target>,
    has_secret: bool,
    encrypted: bool,
}
impl Saved {
    fn vault(&self) -> Result<Vault> {
        let value = self
            .entry()?
            .get_password()
            .map_err(|_| "系统凭据不可用，请重新输入".to_owned())?;
        Ok(match serde_json::from_str(&value) {
            Ok(vault) => vault,
            Err(_) => Vault {
                remote: Some(value),
                encryption: None,
            },
        })
    }
    fn public(&self) -> PublicSettings {
        PublicSettings {
            enabled: self.enabled,
            target: self.target.clone(),
            has_secret: self
                .credential
                .as_deref()
                .is_some_and(|_| self.vault().ok().and_then(|vault| vault.remote).is_some()),
            encrypted: self.encrypted,
        }
    }
    fn entry(&self) -> Result<keyring::Entry> {
        let uuid = self
            .credential
            .as_deref()
            .and_then(|text| uuid::Uuid::parse_str(text).ok())
            .ok_or("请重新保存凭据")?;
        keyring::Entry::new(
            "Afterglow.Sync",
            &format!("{}-{uuid}", self.target.as_ref().ok_or("请选择后端")?.key()),
        )
        .map_err(|_| "无法访问系统凭据库".into())
    }
    fn remote_secret(&self, target: &Target, draft: Option<&str>) -> Result<String> {
        if !target.needs_secret() {
            return Ok(String::new());
        }
        if let Some(secret) = draft.filter(|value| !value.is_empty()) {
            return Ok(secret.to_owned());
        }
        if self.target.as_ref() != Some(target) {
            return Err("新目标需要重新输入凭据".into());
        }
        self.vault()?
            .remote
            .ok_or_else(|| "系统凭据中没有远端访问凭据，请重新输入".into())
    }
    fn encryption_secret(&self, target: &Target, draft: Option<&str>) -> Result<String> {
        if let Some(secret) = draft.filter(|value| !value.is_empty()) {
            return Ok(secret.to_owned());
        }
        if !self.encrypted {
            return Err("请输入数据加密口令".into());
        }
        if self.target.as_ref() != Some(target) {
            return Err("新目标需要重新输入数据加密口令".into());
        }
        self.vault()?
            .encryption
            .ok_or_else(|| "系统凭据中没有数据加密口令，请重新输入".into())
    }
}

fn settings(file: &SettingsFile) -> Result<(Saved, Proxy)> {
    file.sync_settings().map_err(|_| "读取同步设置失败".into())
}
fn lock(file: &SettingsFile) -> Result<File> {
    let dir = file.sync_dir();
    fs::create_dir_all(&dir).map_err(|_| "同步目录不可用")?;
    let lock = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join("sync.lock"))
        .map_err(|_| "同步锁不可用")?;
    lock.try_lock().map_err(|_| "已有同步操作，请稍后重试")?;
    Ok(lock)
}
#[tauri::command]
pub(crate) fn get_sync_settings(file: State<SettingsFile>) -> Result<PublicSettings> {
    Ok(settings(&file)?.0.public())
}
#[tauri::command]
pub(crate) async fn get_sync_size(
    file: State<'_, SettingsFile>,
    library: State<'_, Library>,
) -> Result<wire::Size> {
    let file = file.inner().clone();
    let library = library.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (saved, _) = settings(&file)?;
        let encryption = saved
            .target
            .as_ref()
            .filter(|_| saved.encrypted)
            .map(|target| saved.encryption_secret(target, None))
            .transpose()?;
        wire::measure(&library, encryption.as_deref())
    }).await.map_err(|_| "计算本机同步大小中断")?
}
#[tauri::command]
pub(crate) fn save_sync_settings(
    file: State<SettingsFile>,
    runtime: State<Runtime>,
    enabled: bool,
    target: Option<Target>,
    encrypted: Option<bool>,
    secret: Option<String>,
    encryption_passphrase: Option<String>,
) -> Result<PublicSettings> {
    let _lock = lock(&file)?;
    let (old, _) = settings(&file)?;
    let encrypted = encrypted.unwrap_or(false);
    if enabled && target.is_none() {
        return Err("请选择同步后端".into());
    }
    if old.encrypted && !encrypted && old.target == target {
        return Err("此同步目标已使用数据加密，不能直接关闭加密".into());
    }
    if old.encrypted && encrypted && old.target == target {
        if let Some(draft) = encryption_passphrase.as_deref().filter(|value| !value.is_empty()) {
            let target = target.as_ref().ok_or("请选择同步后端")?;
            if old.encryption_secret(target, None)? != draft {
                return Err("此同步目标已有加密数据，不能直接更换加密口令".into());
            }
        }
    }
    let mut next = Saved {
        enabled,
        target,
        encrypted,
        credential: None,
    };
    if let Some(target) = &next.target {
        target.validate()?;
        let remote = target
            .needs_secret()
            .then(|| old.remote_secret(target, secret.as_deref()))
            .transpose()?;
        let encryption = encrypted
            .then(|| old.encryption_secret(target, encryption_passphrase.as_deref()))
            .transpose()?;
        if remote.is_some() || encryption.is_some() {
            next.credential = Some(uuid::Uuid::new_v4().to_string());
            let value = serde_json::to_string(&Vault { remote, encryption })
                .map_err(|_| "保存系统凭据失败")?;
            next.entry()?
                .set_password(&value)
                .map_err(|_| "保存系统凭据失败")?;
        }
    }
    if file.persist_sync(&next).is_err() {
        if next.credential != old.credential {
            if let Ok(entry) = next.entry() {
                let _ = entry.delete_credential();
            }
        }
        return Err("配置写入失败".into());
    }
    if next.credential != old.credential {
        if let Ok(entry) = old.entry() {
            let _ = entry.delete_credential();
        }
    }
    *runtime.0.lock().unwrap() = Status::default();
    Ok(next.public())
}

#[tauri::command]
pub(crate) async fn test_sync_connection(
    file: State<'_, SettingsFile>,
    target: Target,
    secret: Option<String>,
) -> Result<()> {
    let file = file.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (saved, proxy) = settings(&file)?;
        let secret = saved.remote_secret(&target, secret.as_deref())?;
        target.backend(&secret, proxy)?.probe()
    })
    .await
    .map_err(|_| "连接测试中断")?
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Status {
    phase: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    local_applied: Option<bool>,
    last_success_ms: Option<u64>,
    message: Option<String>,
    preview: Option<String>,
    conflicts: Vec<Conflict>,
}
impl Default for Status {
    fn default() -> Self {
        Self {
            phase: "ready",
            local_applied: None,
            last_success_ms: None,
            message: None,
            preview: None,
            conflicts: vec![],
        }
    }
}
#[derive(Clone, Default)]
pub(crate) struct Runtime(Arc<Mutex<Status>>);
#[derive(Serialize, Deserialize)]
struct Checkpoint {
    last_success_ms: u64,
    base: Bundle,
}
#[derive(Serialize, Deserialize)]
struct Pending {
    local: Bundle,
    merged: Bundle,
    expected_version: Option<String>,
    published_version: Option<String>,
}

fn write_record(path: &Path, value: &impl Serialize) -> Result<()> {
    persist(path, &serde_json::to_vec(value).map_err(|_| "同步记录编码失败")?)
}
fn checkpoint(file: &SettingsFile, target: &Target) -> Result<PathBuf> {
    let id = file
        .library()
        .sync_library_id()
        .map_err(|_| "无法读取本机库标识")?;
    Ok(file.sync_dir().join(format!(
        "{}.json",
        digest(&serde_json::to_vec(&(id, target.key())).unwrap())
    )))
}
fn read_base(path: &Path) -> Result<Option<Checkpoint>> {
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|_| "共同基线损坏，请先恢复备份".into()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err("共同基线不可读".into()),
    }
}

fn last_success(path: &Path) -> Option<u64> {
    fs::read_to_string(path.with_extension("time")).ok()?.parse().ok()
}

#[tauri::command]
pub(crate) fn get_sync_status(file: State<SettingsFile>, runtime: State<Runtime>) -> Result<Status> {
    let mut state = runtime.0.lock().unwrap().clone();
    let (saved, _) = settings(&file)?;
    if !saved.enabled {
        state.phase = "disabled";
    } else if saved.target.is_none() {
        state.phase = "unconfigured";
    }
    if let Some(target) = saved.target {
        let path = checkpoint(&file, &target)?;
        if state.last_success_ms.is_none() && state.local_applied.is_none() {
            state.last_success_ms = last_success(&path);
        }
        if matches!(state.phase, "ready" | "success") {
            if path.with_extension("pending").try_exists().map_err(|_| "无法读取中断记录")? {
                state.phase = "error";
                state.message = Some("上次同步未完成，请重试".into());
            } else if state.last_success_ms.is_some() {
                state.phase = "success";
            }
        }
    }
    Ok(state)
}
#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "camelCase", deny_unknown_fields)]
pub(crate) enum Resolution {
    Cancel,
    All { side: Side },
    Select { choices: BTreeMap<String, Side> },
}

fn persist(path: &Path, bytes: &[u8]) -> Result<()> {
    let save = || -> std::io::Result<()> {
        let mut file = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
        file.write_all(bytes)?;
        file.as_file().sync_all()?;
        file.persist(path)?;
        Ok(())
    };
    save().map_err(|_| "保存同步基线失败，请重试".into())
}

fn synchronize(
    file: &SettingsFile,
    library: &Library,
    resolution: Option<(String, Resolution)>,
) -> Result<Status> {
    synchronize_with_commit(file, library, resolution, |pending, time| fs::rename(pending, time))
}

fn synchronize_with_commit(
    file: &SettingsFile,
    library: &Library,
    resolution: Option<(String, Resolution)>,
    commit_time: impl FnOnce(&Path, &Path) -> std::io::Result<()>,
) -> Result<Status> {
    let (saved, proxy) = settings(file)?;
    if !saved.enabled {
        return Err("同步已关闭".into());
    }
    let target = saved.target.as_ref().ok_or("请选择同步后端")?;
    target.validate()?;
    let path = checkpoint(file, target)?;
    let checkpoint = read_base(&path)?;
    let has_baseline = checkpoint.is_some();
    let last_success_ms = last_success(&path);
    let base = checkpoint.map(|value| value.base).unwrap_or_default();
    if has_baseline {
        library.validate_sync(&base).map_err(|_| "共同基线损坏，请先恢复备份")?;
    }
    let encryption = saved
        .encrypted
        .then(|| saved.encryption_secret(target, None))
        .transpose()?;
    wire::measure(library, encryption.as_deref())?.check()?;
    let secret = saved.remote_secret(target, None)?;
    let backend = target.backend_with_encryption(&secret, encryption.as_deref(), proxy, Some(&path))?;
    let local = library.export_sync().map_err(|_| "本地收藏完整性检查失败")?;
    backend.probe()?;
    let (revision, remote) = backend.fetch_with(&local)?;
    let missing = revision
        .as_deref()
        .is_none_or(|version| version.starts_with("init:"));
    if missing && has_baseline {
        return Err("远端同步清单消失，请核对目标并恢复清单".into());
    }
    library
        .validate_sync(&remote)
        .map_err(|_| "远端收藏或资源完整性检查失败")?;
    let pending_path = path.with_extension("pending");
    let interrupted = match fs::read(&pending_path) {
        Ok(bytes) => {
            if serde_json::from_slice::<u64>(&bytes).is_err() {
                serde_json::from_slice::<Pending>(&bytes).map_err(|_| "中断记录损坏，请核对本机备份")?;
            }
            true
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
        Err(_) => return Err("无法读取中断记录".into()),
    };
    let merge_base = if interrupted { None } else { Some(&base) };
    let (mut merged, conflicts) =
        Bundle::merge_with_base(merge_base, &local, &remote, &BTreeMap::new()).map_err(|_| "无法合并收藏")?;
    let initial = !has_baseline && local != remote;
    if initial || !conflicts.is_empty() || resolution.is_some() {
        let token = digest(
            &serde_json::to_vec(&(
                target.key(),
                &revision,
                digest(&encode(&local, encryption.as_deref())?),
                digest(&encode(&remote, encryption.as_deref())?),
                digest(&encode(&base, encryption.as_deref())?),
            ))
            .map_err(|_| "预览失败")?,
        );
        if let Some((expected, decision)) = resolution {
            if expected.split_once('.').map(|(_, digest)| digest) != Some(token.as_str()) {
                return Err("收藏或远端版本已改变，请重新预览".into());
            }
            let choices = match decision {
                Resolution::All { side } => conflicts
                    .iter()
                    .map(|conflict| (conflict.key.clone(), side.clone()))
                    .collect(),
                Resolution::Select { choices } => choices,
                Resolution::Cancel => {
                    return Ok(Status {
                        last_success_ms,
                        ..Default::default()
                    });
                }
            };
            if choices.len() != conflicts.len()
                || conflicts.iter().any(|item| !choices.contains_key(&item.key))
            {
                return Err("请为每个冲突选择版本".into());
            }
            merged = Bundle::merge_with_base(merge_base, &local, &remote, &choices)
                .map_err(|_| "冲突选择无效")?
                .0;
        } else {
            return Ok(Status {
                phase: "preview",
                local_applied: None,
                last_success_ms,
                preview: Some(format!("{}.{token}", uuid::Uuid::new_v4())),
                conflicts,
                message: Some(if interrupted {
                    "上次同步中断，请逐项核对本机与远端的差异".into()
                } else if initial {
                    format!(
                        "首次同步：本机 {} 部，远端 {} 部，请确认合并",
                        local.work_count(),
                        remote.work_count()
                    )
                } else {
                    "请为冲突的记录或字段选择版本".into()
                }),
            });
        }
    }
    library
        .validate_sync(&merged)
        .map_err(|_| "合并结果未通过完整性检查")?;
    let publish = remote != merged || missing || backend.needs_migration();
    let mut pending = Pending {
        local,
        merged,
        expected_version: revision.clone(),
        published_version: None,
    };
    write_record(&pending_path, &pending)?;
    if publish {
        pending.published_version = Some(backend.publish(revision.as_deref(), &pending.merged)?);
        write_record(&pending_path, &pending)?;
    }
    let applied = library
        .apply_sync(&pending.local, &pending.merged)
        .map_err(|_| "本地提交失败，请重新同步；原收藏已保留")?;
    let time = now();
    let finish = || -> Result<()> {
        if matches!(applied, afterglow_store::json::sync::ApplyOutcome::NeedsRecovery) {
            return Err("请核对本机恢复日志和备份".into());
        }
        write_record(
            &path,
            &Checkpoint {
                base: pending.merged,
                last_success_ms: time,
            },
        )?;
        persist(&pending_path, time.to_string().as_bytes())?;
        commit_time(&pending_path, &path.with_extension("time")).map_err(|_| "提交同步完成时间失败，请重试".into())
    };
    if let Err(reason) = finish() {
        return Ok(Status {
            phase: "error",
            local_applied: Some(true),
            last_success_ms,
            message: Some(format!("本地收藏已应用，同步收尾未完成。{reason}")),
            ..Default::default()
        });
    }
    Ok(Status {
        phase: "success",
        last_success_ms: Some(time),
        ..Default::default()
    })
}
async fn execute(
    file: SettingsFile,
    library: Library,
    runtime: Runtime,
    resolution: Option<(String, Resolution)>,
) -> Result<Status> {
    tauri::async_runtime::spawn_blocking(move || {
        let _lock = lock(&file)?;
        if let Some((token, decision)) = &resolution {
            let mut state = runtime.0.lock().unwrap();
            if state.phase != "preview" || state.preview.as_ref() != Some(token) {
                return Err("预览已过期".into());
            }
            state.preview = None;
            if matches!(decision, Resolution::Cancel) {
                *state = Status {
                    last_success_ms: state.last_success_ms,
                    ..Default::default()
                };
                return Ok(state.clone());
            }
        }
        {
            let mut state = runtime.0.lock().unwrap();
            *state = Status {
                phase: "running",
                last_success_ms: state.last_success_ms,
                ..Default::default()
            };
        }
        let result = synchronize(&file, &library, resolution);
        let mut state = runtime.0.lock().unwrap();
        match &result {
            Ok(status) => *state = status.clone(),
            Err(error) => {
                *state = Status {
                    phase: "error",
                    last_success_ms: state.last_success_ms,
                    message: Some(error.clone()),
                    ..Default::default()
                }
            }
        }
        result
    })
    .await
    .map_err(|_| "同步任务中断")?
}
#[tauri::command]
pub(crate) async fn run_sync(
    file: State<'_, SettingsFile>,
    library: State<'_, Library>,
    runtime: State<'_, Runtime>,
) -> Result<Status> {
    execute(
        file.inner().clone(),
        library.inner().clone(),
        runtime.inner().clone(),
        None,
    )
    .await
}
#[tauri::command]
pub(crate) async fn resolve_sync(
    file: State<'_, SettingsFile>,
    library: State<'_, Library>,
    runtime: State<'_, Runtime>,
    preview: String,
    resolution: Resolution,
) -> Result<Status> {
    execute(
        file.inner().clone(),
        library.inner().clone(),
        runtime.inner().clone(),
        Some((preview, resolution)),
    )
    .await
}
