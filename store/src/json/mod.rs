mod codec;
pub mod import;
mod migration;
pub mod sync;

use crate::Result;
use rusqlite::Connection;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fs::{self, File}, io::{self, Write}, path::{Path, PathBuf}, sync::atomic::{AtomicU64, Ordering}};

const CONFLICT: &str = "作品文件已改变，请重新载入后再保存";

#[derive(Clone)]
pub struct Library {
    root: PathBuf,
    legacy: PathBuf,
}

pub struct Snapshot {
    pub db: Connection,
    pub issues: Vec<String>,
    revisions: BTreeMap<i64, String>,
    manifest: Vec<u8>,
}

impl Snapshot {
    pub fn revision(&self, work_id: i64) -> Option<&str> {
        self.revisions.get(&work_id).map(String::as_str)
    }
}

#[derive(Deserialize)]
struct Manifest {
    version: u32,
    library_id: String,
}

fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|byte| format!("{byte:02x}")).collect()
}

fn ids(db: &Connection) -> Result<Vec<i64>> {
    Ok(db.prepare("SELECT work_id FROM works ORDER BY work_id")?
        .query_map([], |row| row.get(0))?.collect::<rusqlite::Result<_>>()?)
}

fn safe_path(path: &Path) -> Result<()> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => Err(format!("不允许个人库路径链接到其他位置：{}", path.file_name().unwrap_or_default().to_string_lossy()).into()),
        Ok(_) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.into()),
    }
}

fn blob_path(root: &Path, name: &str) -> Result<PathBuf> {
    let (hash, extension) = name.split_once('.').ok_or("无效资源文件名")?;
    if hash.len() != 64 || !hash.bytes().all(|digit| digit.is_ascii_hexdigit() && !digit.is_ascii_uppercase())
        || !matches!(extension, "jpg" | "png" | "webp" | "gif" | "bin") {
        return Err("无效资源文件名".into());
    }
    let directory = root.join("assets");
    safe_path(&directory)?;
    let file = directory.join(name);
    safe_path(&file)?;
    Ok(file)
}

fn move_new(from: &Path, to: &Path) -> io::Result<()> {
    // Android 禁止应用创建硬链接。无覆盖重命名失败时，迁移还需对照暂存文件。
    let mut stage = tempfile::TempPath::try_from_path(from)?;
    stage.disable_cleanup(true);
    stage.persist_noclobber(to).map_err(Into::into)
}

fn checked_write(path: &Path, bytes: &[u8], replace: bool, check: impl FnOnce() -> Result<()>) -> Result<()> {
    static SEQUENCE: AtomicU64 = AtomicU64::new(0);
    let (stage, mut file) = loop {
        let seq = SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let stage = path.with_file_name(format!(".afterglow-{}-{seq}.tmp", std::process::id()));
        match File::create_new(&stage) {
            Ok(file) => break (stage, file),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error.into()),
        }
    };
    let result = (|| {
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        check()?;
        if replace { fs::rename(&stage, path)?; } else { move_new(&stage, path)?; }
        Ok(())
    })();
    if result.is_err() { let _ = fs::remove_file(stage); }
    result
}

fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    checked_write(path, bytes, true, || safe_path(path))
}

fn publish_asset(root: &Path, name: &str, bytes: &[u8]) -> Result<()> {
    let path = blob_path(root, name)?;
    match fs::read(&path) {
        Ok(existing) if existing == bytes => Ok(()),
        Ok(_) => Err(format!("assets/{name}：资源内容与哈希不符").into()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => checked_write(&path, bytes, false, || Ok(())),
        Err(error) => Err(error.into()),
    }
}

impl Library {
    pub fn new(root: PathBuf, legacy: PathBuf) -> Self { Self { root, legacy } }

    pub fn check_backup_directory(&self, directory: &Path) -> Result<()> {
        let path = directory.canonicalize()?;
        let root = self.root.canonicalize()?;
        if path.starts_with(root.join("works")) || path.starts_with(root.join("assets")) {
            return Err("请将备份保存到作品和资源目录之外".into());
        }
        Ok(())
    }

    fn lock(&self) -> Result<File> {
        safe_path(&self.root)?;
        fs::create_dir_all(&self.root)?;
        let path = self.root.join("library.lock");
        safe_path(&path)?;
        let lock = File::options().read(true).write(true).create(true).truncate(false).open(path)?;
        lock.lock()?;
        sync::recover(&self.root)?;
        let manifest = self.root.join("library.json");
        safe_path(&manifest)?;
        if !manifest.try_exists()? { migration::initialize(&self.root, &self.legacy)?; }
        Ok(lock)
    }

    fn load(&self, only: Option<i64>) -> Result<Snapshot> {
        self.load_with(only, codec::decode)
    }

    fn load_with(&self, only: Option<i64>, decode: fn(&mut Connection, i64, &Path, &[u8]) -> Result<()>) -> Result<Snapshot> {
        let manifest = fs::read(self.root.join("library.json")).map_err(|e| format!("library.json：{e}"))?;
        let header: Manifest = serde_json::from_slice(manifest.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&manifest))
            .map_err(|e| format!("library.json：{e}"))?;
        if header.library_id.len() != 32 || !header.library_id.bytes().all(|digit| digit.is_ascii_hexdigit()) {
            return Err("library.json：无效库标识".into());
        }
        let mut result = Snapshot { db: crate::prepare(Connection::open_in_memory()?)?, issues: Vec::new(), revisions: BTreeMap::new(), manifest };
        if only.is_none() {
            result.db.execute_batch("CREATE INDEX events_by_round_order ON events(round_id,event_order)")?;
        }
        if header.version != 1 { result.issues.push(format!("library.json：不支持库版本 {}，请使用兼容版本打开", header.version)); }
        let works = self.root.join("works");
        safe_path(&works)?;
        let mut load_work = |id, path: &Path| -> Result<()> {
            safe_path(path)?;
            let bytes = fs::read(path)?;
            decode(&mut result.db, id, &self.root, &bytes)?;
            result.revisions.insert(id, format!("{}:{}", header.library_id, digest(&bytes)));
            Ok(())
        };
        if let Some(id) = only {
            let path = works.join(format!("{id}.json"));
            load_work(id, &path).map_err(|error| format!("works/{id}.json：{error}"))?;
        } else {
            let mut paths = fs::read_dir(&works).map_err(|e| format!("works/：{e}"))?
                .map(|entry| entry.map(|entry| entry.path())).collect::<io::Result<Vec<_>>>()?;
            paths.sort();
            for path in paths {
                if !path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("json")) { continue; }
                let name = path.file_name().unwrap().to_string_lossy();
                let id = name.strip_suffix(".json").and_then(|stem| stem.parse::<i64>().ok())
                    .filter(|id| *id > 0 && format!("{id}.json") == name);
                let read = id.ok_or_else(|| "作品文件名应为正整数标识.json".into()).and_then(|id| load_work(id, &path));
                if let Err(error) = read { result.issues.push(format!("works/{name}：{error}")); }
            }
        }
        Ok(result)
    }

    pub fn snapshot(&self) -> Result<Snapshot> {
        let _lock = self.lock()?;
        self.load(None)
    }

    pub fn catalog(&self) -> Result<Snapshot> {
        let _lock = self.lock()?;
        let snapshot = self.load_with(None, codec::decode_catalog)?;
        snapshot.db.pragma_update(None, "query_only", true)?;
        Ok(snapshot)
    }

    pub fn work_snapshot(&self, id: i64) -> Result<Snapshot> {
        let _lock = self.lock()?;
        self.load(Some(id))
    }

    pub fn restore_empty(&self, source: &Path) -> Result<usize> {
        let _lock = self.lock()?;
        let current = self.load(None)?;
        if !current.issues.is_empty() { return Err(current.issues.join("\n").into()); }
        let works = self.root.join("works");
        let check_empty = || -> Result<()> {
            safe_path(&works)?;
            if fs::read_dir(&works)?.next().transpose()?.is_some() { return Err("个人库已有收藏，仅可恢复到空的个人库".into()); }
            let manifest = self.root.join("library.json");
            safe_path(&manifest)?;
            if fs::read(manifest)? != current.manifest { return Err("library.json 已改变，请重新载入后再恢复".into()); }
            Ok(())
        };
        check_empty()?;
        if fs::canonicalize(source)? == fs::canonicalize(&self.root)? { return Err("请选择另一份收藏备份".into()); }
        let nonce: String = current.db.query_row("SELECT lower(hex(randomblob(16)))", [], |row| row.get(0))?;
        let stage = self.root.join(format!(".restore-{nonce}"));
        fs::create_dir(&stage)?;
        let result = (|| {
            let count = migration::stage_restore(source, &stage)?;
            for entry in fs::read_dir(stage.join("assets"))? {
                let entry = entry?;
                let bytes = fs::read(entry.path())?;
                publish_asset(&self.root, entry.file_name().to_str().ok_or("无效资源文件名")?, &bytes)?;
            }
            check_empty()?;
            fs::rename(stage.join("works"), &works).map_err(|e| format!("无法将已校验的收藏恢复到个人库：{e}"))?;
            Ok(count)
        })();
        let _ = fs::remove_dir_all(&stage);
        result
    }

    pub fn write<T>(&self, expected: Option<(i64, &str)>, operation: impl FnOnce(&mut Connection) -> Result<(i64, T)>) -> Result<T> {
        let _lock = self.lock()?;
        let mut snapshot = self.load(None)?;
        if !snapshot.issues.is_empty() { return Err(format!("个人库只读。{}", snapshot.issues.join("\n")).into()); }
        if expected.is_some_and(|(id, version)| snapshot.revision(id) != Some(version)) { return Err(CONFLICT.into()); }
        let changes = snapshot.db.total_changes();
        let (id, value) = operation(&mut snapshot.db)?;
        if expected.is_some_and(|(target, _)| target != id) { return Err("作品归属不符，请重新载入".into()); }
        let work_path = self.root.join("works").join(format!("{id}.json"));
        let original = snapshot.revision(id);
        let check = || -> Result<()> {
            let manifest = self.root.join("library.json");
            safe_path(&manifest)?;
            safe_path(work_path.parent().unwrap())?;
            safe_path(&work_path)?;
            if fs::read(manifest)? != snapshot.manifest { return Err("library.json 已改变，请重新载入后再保存".into()); }
            match (fs::read(&work_path), original) {
                (Ok(bytes), Some(revision)) if revision.rsplit_once(':').is_some_and(|(_, hash)| digest(&bytes) == hash) => Ok(()),
                (Err(error), None) if error.kind() == io::ErrorKind::NotFound => Ok(()),
                (Err(error), _) if error.kind() != io::ErrorKind::NotFound => Err(error.into()),
                _ => Err(CONFLICT.into()),
            }
        };
        if snapshot.db.total_changes() == changes { check()?; return Ok(value); }
        let exists = snapshot.db.query_row("SELECT EXISTS(SELECT 1 FROM works WHERE work_id=?1)", [id], |row| row.get::<_, bool>(0))?;
        if exists {
            let bytes = codec::encode(&snapshot.db, id, &self.root)?;
            checked_write(&work_path, &bytes, original.is_some(), check)?;
        } else {
            check()?;
            let deleted = self.load(Some(id))?;
            let old_assets = codec::asset_names(&deleted.db, Some(id))?;
            check()?;
            fs::remove_file(&work_path)?;
            if !old_assets.is_empty() {
                let current = self.load(None)?;
                if !current.issues.is_empty() { return Err(format!("作品已删除。其他文件有变化，已保留资源：{}", current.issues.join("\n")).into()); }
                let remaining = codec::asset_names(&current.db, None)?;
                for name in old_assets.difference(&remaining) {
                    let path = blob_path(&self.root, name)?;
                    if !name.starts_with(&digest(&fs::read(&path)?)) { return Err(format!("作品已删除，已保留内容改变的 assets/{name}").into()); }
                    fs::remove_file(path).map_err(|e| format!("作品已删除，清理 assets/{name} 失败：{e}"))?;
                }
            }
        }
        Ok(value)
    }
}
