use afterglow_store::json::{
    Library,
    sync::{ApplyOutcome, Bundle, Conflict, Side},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    io::{Read, Write},
    sync::Mutex,
};
use tauri::{AppHandle, State};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_fs::{FilePath, FsExt, OpenOptions};

type Result<T> = std::result::Result<T, String>;
pub(crate) const LIMIT: usize = 64 * 1024 * 1024;

struct LimitedWriter<W> {
    output: W,
    remaining: usize,
}

impl<W: Write> Write for LimitedWriter<W> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if bytes.len() > self.remaining {
            return Err(std::io::Error::other("收藏快照超过 64 MiB"));
        }
        let count = self.output.write(bytes)?;
        self.remaining -= count;
        Ok(count)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.output.flush()
    }
}

fn write_snapshot(bundle: &Bundle, output: impl Write) -> Result<()> {
    let writer = LimitedWriter {
        output,
        remaining: LIMIT,
    };
    serde_json::to_writer(writer, &(1, bundle)).map_err(|e| e.to_string())
}

pub(crate) fn encode(bundle: &Bundle) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    write_snapshot(bundle, &mut data)?;
    Ok(data)
}

pub(crate) fn decode(bytes: &[u8]) -> Result<Bundle> {
    if bytes.len() > LIMIT {
        return Err("收藏快照超过 64 MiB".into());
    }
    let (version, bundle): (u32, Bundle) =
        serde_json::from_slice(bytes).map_err(|_| "收藏快照格式无效")?;
    if version != 1 {
        return Err("不支持的快照版本".into());
    }
    Ok(bundle)
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "camelCase", deny_unknown_fields)]
pub(crate) enum Resolution {
    Cancel,
    All { side: Side },
    Select { choices: BTreeMap<String, Side> },
}

impl Resolution {
    pub(crate) fn choices(self, conflicts: &[Conflict]) -> Result<Option<BTreeMap<String, Side>>> {
        let choices = match self {
            Self::Cancel => return Ok(None),
            Self::All { side } => conflicts
                .iter()
                .map(|item| (item.key.clone(), side.clone()))
                .collect(),
            Self::Select { choices } => choices,
        };
        if choices.len() != conflicts.len()
            || conflicts
                .iter()
                .any(|item| !choices.contains_key(&item.key))
        {
            return Err("请为每个冲突选择版本".into());
        }
        Ok(Some(choices))
    }
}

#[tauri::command(async)]
pub(crate) fn export_backup(app: AppHandle, library: State<Library>) -> Result<Option<usize>> {
    let snapshot = library.export_sync().map_err(|e| e.to_string())?;
    let data = encode(&snapshot)?;
    let Some(path) = app
        .dialog()
        .file()
        .add_filter("Afterglow", &["json"])
        .set_file_name("Afterglow.json")
        .blocking_save_file()
    else {
        return Ok(None);
    };

    #[cfg(windows)]
    {
        let path = path.into_path().map_err(|e| e.to_string())?;
        let directory = path.parent().ok_or("请指定备份文件夹")?;
        library
            .check_backup_directory(directory)
            .map_err(|e| e.to_string())?;
        let mut file = tempfile::NamedTempFile::new_in(directory).map_err(|e| e.to_string())?;
        file.write_all(&data)
            .and_then(|_| file.as_file().sync_all())
            .map_err(|e| e.to_string())?;
        file.persist_noclobber(path)
            .map_err(|e| match e.error.kind() {
                std::io::ErrorKind::AlreadyExists => "文件已存在，请使用新的备份文件名".into(),
                _ => e.error.to_string(),
            })?;
    }
    #[cfg(target_os = "android")]
    {
        let mut options = OpenOptions::new();
        options.write(true).truncate(true);
        let mut file = app
            .fs()
            .open(path, options)
            .map_err(|_| "无法打开备份文件，请检查保存位置")?;
        file.write_all(&data)
            .and_then(|_| file.flush())
            .map_err(|_| "备份写入失败，请检查可用空间并重新导出")?;
    }
    Ok(Some(snapshot.work_count()))
}

#[derive(Serialize)]
pub(crate) struct Preview {
    token: String,
    added: usize,
    identical: usize,
    updated: usize,
    conflicts: Vec<Conflict>,
}

struct Import {
    token: String,
    path: FilePath,
    digest: [u8; 32],
    library_id: String,
    local: Bundle,
}

#[derive(Default)]
pub(crate) struct Pending(Mutex<Option<Import>>);

impl Pending {
    fn preview(&self, library: &Library, path: FilePath, data: &[u8]) -> Result<Preview> {
        let incoming = decode(data)?;
        library
            .validate_sync(&incoming)
            .map_err(|e| format!("备份校验失败：{e}"))?;
        let library_id = library.sync_library_id().map_err(|e| e.to_string())?;
        let local = library.export_sync().map_err(|e| e.to_string())?;
        let plan = local.plan_import(&incoming).map_err(|e| e.to_string())?;
        let preview = Preview {
            token: uuid::Uuid::new_v4().to_string(),
            added: plan.added,
            identical: plan.identical,
            updated: plan.updated,
            conflicts: plan.conflicts,
        };
        *self.0.lock().map_err(|_| "备份预览不可用")? = Some(Import {
            token: preview.token.clone(),
            path,
            digest: Sha256::digest(data).into(),
            library_id,
            local,
        });
        Ok(preview)
    }

    fn resolve(
        &self,
        library: &Library,
        token: &str,
        resolution: Resolution,
        read: impl FnOnce(FilePath) -> Result<Vec<u8>>,
    ) -> Result<Option<String>> {
        let import = self
            .0
            .lock()
            .map_err(|_| "备份预览不可用")?
            .take_if(|item| item.token == token)
            .ok_or("预览已过期，请重新选择备份")?;
        if matches!(resolution, Resolution::Cancel) {
            return Ok(None);
        }
        let data = read(import.path)?;
        if Sha256::digest(&data).as_slice() != import.digest {
            return Err("备份文件已更改，请重新选择并预览".into());
        }
        let incoming = decode(&data)?;
        drop(data);
        let plan = import
            .local
            .plan_import(&incoming)
            .map_err(|e| e.to_string())?;
        let Some(choices) = resolution.choices(&plan.conflicts)? else {
            return Ok(None);
        };
        let merged = plan
            .merge(&import.local, incoming, choices)
            .map_err(|e| e.to_string())?;
        write_snapshot(&merged, std::io::sink()).map_err(|e| format!("合并后无法导出备份：{e}"))?;
        let status = library
            .apply_import(&import.library_id, &import.local, &merged)
            .map_err(|e| e.to_string())?;
        Ok(Some(match status {
            ApplyOutcome::Complete => format!("导入完成，当前共 {} 部作品。", merged.work_count()),
            ApplyOutcome::NeedsRecovery => "收藏已写入，清理尚未完成，请重新打开应用核对。".into(),
        }))
    }
}

#[tauri::command(async)]
pub(crate) fn preview_backup(
    app: AppHandle,
    library: State<Library>,
    pending: State<Pending>,
) -> Result<Option<Preview>> {
    let Some(path) = app
        .dialog()
        .file()
        .add_filter("Afterglow", &["json"])
        .blocking_pick_file()
    else {
        return Ok(None);
    };
    let bytes = read_backup(&app, path.clone())?;
    pending.preview(&library, path, &bytes).map(Some)
}

fn read_backup(app: &AppHandle, path: FilePath) -> Result<Vec<u8>> {
    let mut options = OpenOptions::new();
    options.read(true);
    let file = app
        .fs()
        .open(path, options)
        .map_err(|_| "无法打开备份文件，请重新选择")?;
    let mut bytes = Vec::new();
    file.take(LIMIT as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "备份读取失败，请检查文件")?;
    Ok(bytes)
}

#[tauri::command(async)]
pub(crate) fn resolve_backup(
    app: AppHandle,
    library: State<Library>,
    pending: State<Pending>,
    token: String,
    resolution: Resolution,
) -> Result<Option<String>> {
    pending.resolve(&library, &token, resolution, |path| read_backup(&app, path))
}

#[cfg(test)]
mod tests {
    use super::*;
    use afterglow_store::{
        ManualState, add_note, collect_manual_wanted,
        source::{SourceWork, collect_source},
    };

    #[test]
    fn import_validates_before_merge_and_keeps_local_assets_on_cancel_or_conflict() {
        let root = tempfile::tempdir().unwrap();
        let library = |name: &str| Library::new(root.path().join(name), root.path().join("unused"));
        let desktop = library("desktop");
        let phone = library("phone");
        let image =
            b"GIF89a\x01\0\x01\0\x80\0\0\0\0\0\xff\xff\xff,\0\0\0\0\x01\0\x01\0\0\x02\x02D\x01\0;";
        desktop
            .write(None, |db| {
                let work = SourceWork {
                    source_id: "douban",
                    source_name: "豆瓣",
                    category: "book",
                    external_id: "1",
                    title: "海边",
                    snapshot: r#"{"title":"海边"}"#,
                };
                let id =
                    collect_source(db, &work, Some(("image/gif", image)), ManualState::Wanted)?;
                add_note(db, id, "first-note", "离线感想")?;
                Ok((id, ()))
            })
            .unwrap();
        std::fs::write(
            root.path().join("desktop/settings.json"),
            r#"{"proxy":"local-only"}"#,
        )
        .unwrap();
        let bytes = encode(&desktop.export_sync().unwrap()).unwrap();
        assert!(!std::str::from_utf8(&bytes).unwrap().contains("local-only"));
        let pending = Pending::default();
        let path = root.path().join("Afterglow.json");
        let select = |data: &[u8]| {
            std::fs::write(&path, data).unwrap();
            pending.preview(&phone, FilePath::Path(path.clone()), data)
        };
        let read =
            |file: FilePath| std::fs::read(file.into_path().unwrap()).map_err(|e| e.to_string());
        let resolve = |token: &str, resolution| pending.resolve(&phone, token, resolution, read);
        let preview = select(&bytes).unwrap();
        assert_eq!(
            (preview.added, preview.identical, preview.conflicts.len()),
            (1, 0, 0)
        );
        let keep = || Resolution::All { side: Side::Local };
        assert!(desktop.check_backup_directory(root.path()).is_ok());
        for dir in ["works", "assets"] {
            assert!(
                desktop
                    .check_backup_directory(&root.path().join("desktop").join(dir))
                    .is_err()
            );
        }
        std::fs::write(&path, b"[]").unwrap();
        assert!(
            resolve(&preview.token, keep())
                .unwrap_err()
                .contains("已更改")
        );
        assert_eq!(phone.export_sync().unwrap().work_count(), 0);
        let preview = select(&bytes).unwrap();
        assert!(
            pending
                .resolve(&library("other"), &preview.token, keep(), read)
                .is_err()
        );
        assert_eq!(library("other").export_sync().unwrap().work_count(), 0);
        let preview = select(&bytes).unwrap();
        resolve(&preview.token, keep()).unwrap();
        let original = library("phone").export_sync().unwrap();
        assert_eq!(original, desktop.export_sync().unwrap());
        assert!(resolve(&preview.token, keep()).is_err());
        let mut broken: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        *broken[1]["assets"]
            .as_object_mut()
            .unwrap()
            .values_mut()
            .next()
            .unwrap() = "eA==".into();
        assert!(select(&serde_json::to_vec(&broken).unwrap()).is_err());
        assert!(select(b"[").is_err());
        let again = select(&bytes).unwrap();
        assert_eq!((again.added, again.identical), (0, 1));
        std::fs::remove_file(&path).unwrap();
        assert!(resolve(&again.token, Resolution::Cancel).unwrap().is_none());
        assert_eq!(phone.export_sync().unwrap(), original);

        desktop
            .write(None, |db| {
                add_note(db, 1, "second-note", "电脑感想")?;
                Ok((1, ()))
            })
            .unwrap();
        let changed = encode(&desktop.export_sync().unwrap()).unwrap();
        phone
            .write(None, |db| {
                add_note(db, 1, "mobile-note", "手机感想")?;
                Ok((1, ()))
            })
            .unwrap();
        let preview = select(&changed).unwrap();
        assert_eq!((preview.updated, preview.conflicts.len()), (1, 0));
        resolve(&preview.token, keep()).unwrap();
        let both = phone.export_sync().unwrap();
        let notes = String::from_utf8(encode(&both).unwrap()).unwrap();
        assert!(notes.contains("手机感想") && notes.contains("电脑感想"));
        let preview = select(&changed).unwrap();
        assert_eq!((preview.updated, preview.identical), (0, 1));
        resolve(&preview.token, keep()).unwrap();
        assert_eq!(phone.export_sync().unwrap(), both);
        desktop
            .write(None, |db| {
                add_note(db, 1, "mobile-note", "同一事件的另一个版本")?;
                Ok((1, ()))
            })
            .unwrap();
        let changed = encode(&desktop.export_sync().unwrap()).unwrap();
        let preview = select(&changed).unwrap();
        assert_eq!(preview.conflicts.len(), 1);
        assert!(
            resolve(
                &preview.token,
                Resolution::Select {
                    choices: BTreeMap::new()
                }
            )
            .is_err()
        );
        let preview = select(&changed).unwrap();
        phone
            .write(None, |db| {
                Ok((collect_manual_wanted(db, "local", "book", "手机收藏")?, ()))
            })
            .unwrap();
        let replace = || Resolution::All { side: Side::Remote };
        assert!(resolve(&preview.token, replace()).is_err());
        let before = phone.export_sync().unwrap();
        let preview = select(&changed).unwrap();
        resolve(&preview.token, keep()).unwrap();
        assert_eq!(phone.export_sync().unwrap(), before);
        let preview = select(&changed).unwrap();
        resolve(&preview.token, replace()).unwrap();
        let reopened = library("phone").export_sync().unwrap();
        assert_eq!(reopened.work_count(), 2);
        assert!(
            String::from_utf8(encode(&reopened).unwrap())
                .unwrap()
                .contains("同一事件的另一个版本")
        );
    }
}
