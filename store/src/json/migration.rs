use super::{atomic_write, codec, ids, safe_path};
use crate::Result;
use rusqlite::{
    Connection, OpenFlags,
    backup::{Backup, StepResult},
};
use std::{fs, path::Path};

fn snapshot(legacy: &Path) -> Result<Connection> {
    let mut snapshot = Connection::open_in_memory()?;
    safe_path(legacy)?;
    if legacy.try_exists()? {
        let original = Connection::open_with_flags(legacy, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        if !matches!(
            Backup::new(&original, &mut snapshot)?.step(-1)?,
            StepResult::Done
        ) {
            return Err("旧库正被占用，请关闭旧版应用后重试".into());
        }
        let app: i32 = snapshot.query_row("PRAGMA application_id", [], |row| row.get(0))?;
        if app != i32::from_be_bytes(*b"AGLW") {
            return Err("现有文件不是有效的 Afterglow 个人库".into());
        }
        let integrity: String =
            snapshot.query_row("PRAGMA integrity_check", [], |row| row.get(0))?;
        if integrity != "ok" {
            return Err(format!("旧库完整性检查失败：{integrity}").into());
        }
    }
    crate::prepare(snapshot)
}

fn verify_rows(original: &Connection, restored: &Connection) -> Result<()> {
    for (table, order) in [
        ("works", "work_id"),
        ("rounds", "round_id"),
        ("events", "event_id"),
        ("assets", "work_id, asset_key"),
        ("game_works", "work_id"),
        ("game_rounds", "round_id"),
        ("game_events", "request_id"),
        ("game_requests", "request_id"),
    ] {
        let sql = format!("SELECT * FROM {table} ORDER BY {order}");
        let mut source = original.prepare(&sql)?;
        let mut check = restored.prepare(&sql)?;
        let columns = source.column_names().map(str::to_owned).collect::<Vec<_>>();
        let mut source = source.query([])?;
        let mut check = check.query([])?;
        loop {
            match (source.next()?, check.next()?) {
                (None, None) => break,
                (Some(old), Some(new)) => {
                    for (index, name) in columns.iter().enumerate() {
                        if old.get_ref(index)? == new.get_ref(index)? {
                            continue;
                        }
                        if name.ends_with("_json") {
                            let parse =
                                |value: &str| serde_json::from_str::<serde_json::Value>(value);
                            if let (Some(before), Some(after)) = (
                                old.get::<_, Option<String>>(index)?,
                                new.get::<_, Option<String>>(index)?,
                            ) {
                                if parse(&before)? == parse(&after)? {
                                    continue;
                                }
                            }
                        }
                        return Err(format!("迁移后 {table}.{name} 内容不一致").into());
                    }
                }
                _ => return Err(format!("迁移后 {table} 行数不一致").into()),
            }
        }
    }
    Ok(())
}

fn check_existing(stage: &Path, destination: &Path) -> Result<()> {
    safe_path(destination)?;
    if destination.try_exists()? {
        for entry in fs::read_dir(destination)? {
            let entry = entry?;
            let path = entry.path();
            safe_path(&path)?;
            let expected = stage.join(entry.file_name());
            if !entry.file_type()?.is_file()
                || !expected.try_exists()?
                || fs::read(&path)? != fs::read(expected)?
            {
                return Err(format!(
                    "{} 与迁移快照冲突，请先备份并移走冲突文件",
                    entry.file_name().to_string_lossy()
                )
                .into());
            }
        }
    }
    Ok(())
}

fn install(stage: &Path, destination: &Path) -> Result<()> {
    let name = destination.file_name().unwrap().to_string_lossy();
    match super::move_new(stage, destination) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            safe_path(destination)?;
            if fs::read(destination)? == fs::read(stage)? {
                Ok(())
            } else {
                Err(format!("{name} 已被修改，请重新载入").into())
            }
        }
        Err(error) => Err(format!("无法保存 {name}：{error}").into()),
    }
}

fn build(stage: &Path, manifest: &[u8], source: &Connection) -> Result<()> {
    for folder in ["works", "assets"] {
        fs::create_dir(stage.join(folder))?;
    }
    let mut restored = crate::open(Path::new(":memory:"))?;
    for id in ids(source)? {
        let path = stage.join("works").join(format!("{id}.json"));
        atomic_write(&path, &codec::encode(source, id, stage)?)?;
        codec::decode(&mut restored, id, stage, &fs::read(&path)?)
            .map_err(|error| format!("校验作品 {id}.json 失败：{error}"))?;
    }
    verify_rows(source, &restored)?;
    atomic_write(&stage.join("library.json"), manifest)
}

fn publish_files(stage: &Path, root: &Path) -> Result<()> {
    for folder in ["assets", "works"] {
        check_existing(&stage.join(folder), &root.join(folder))?;
    }
    for folder in ["assets", "works"] {
        let dest = root.join(folder);
        fs::create_dir_all(&dest)?;
        safe_path(&dest)?;
        let entries = fs::read_dir(stage.join(folder))?.collect::<std::io::Result<Vec<_>>>()?;
        for entry in entries {
            install(&entry.path(), &dest.join(entry.file_name()))?;
        }
    }
    install(&stage.join("library.json"), &root.join("library.json"))
}

pub(super) fn initialize(root: &Path, legacy: &Path) -> Result<()> {
    let source = snapshot(legacy).map_err(|error| format!("读取旧库失败：{error}"))?;
    let library_id: String =
        source.query_row("SELECT lower(hex(randomblob(16)))", [], |row| row.get(0))?;
    let stage = root.join(format!(".migration-{library_id}"));
    fs::create_dir(&stage)?;
    let manifest =
        serde_json::to_vec_pretty(&serde_json::json!({"version": 1, "library_id": library_id}))?;
    let result = build(&stage, &manifest, &source).and_then(|()| publish_files(&stage, root));
    let _ = fs::remove_dir_all(stage);
    result
}

pub(super) fn stage_restore(source: &Path, stage: &Path) -> Result<usize> {
    safe_path(source)?;
    safe_path(&source.join("library.json"))?;
    for folder in ["works", "assets"] {
        let path = source.join(folder);
        safe_path(&path)?;
        if !path.is_dir() {
            return Err(format!("缺少备份目录 {folder}").into());
        }
    }
    let backup = super::Library::new(source.into(), Default::default()).load(None)?;
    if !backup.issues.is_empty() {
        return Err(backup.issues.join("\n").into());
    }
    build(stage, &backup.manifest, &backup.db)?;
    Ok(backup.revisions.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn fixture() -> (PathBuf, PathBuf, PathBuf) {
        let nonce: String = Connection::open_in_memory()
            .unwrap()
            .query_row("SELECT hex(randomblob(16))", [], |row| row.get(0))
            .unwrap();
        let base = std::env::temp_dir().join(format!("afterglow-migrate-test-{nonce}"));
        let root = base.join("Documents");
        fs::create_dir_all(&root).unwrap();
        let legacy = base.join("library.sqlite3");
        (base, root, legacy)
    }

    #[test]
    fn migrates_committed_wal_and_upgrades_only_the_snapshot() {
        let (base, root, legacy) = fixture();
        let old = Connection::open(&legacy).unwrap();
        old.execute_batch(include_str!("../../tests/fixtures/v1.sql"))
            .unwrap();
        old.pragma_update(None, "application_id", i32::from_be_bytes(*b"AGLW"))
            .unwrap();
        old.execute_batch("PRAGMA user_version=1; PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0;
            INSERT INTO works VALUES(7,'book','旧书','manual-7',10,NULL);
            INSERT INTO events(event_id,work_id,event_order,kind,time_precision,submitted_at_ms,occurred_at_ms,note_text)
            VALUES('old-note',7,1,'note','instant',20,20,'离线感想');").unwrap();
        let original = fs::read(&legacy).unwrap();
        let settings = b"{ \"layout\": \"grid4\" }\r\n";
        fs::write(root.join("settings.json"), settings).unwrap();
        initialize(&root, &legacy).unwrap();
        let bytes = fs::read(root.join("works/7.json")).unwrap();
        let mut restored = crate::open(Path::new(":memory:")).unwrap();
        super::super::codec::decode(&mut restored, 7, &root, &bytes).unwrap();
        assert_eq!(restored.query_row("SELECT note_text FROM events WHERE event_id='old-note' AND work_id=7 AND occurred_at_ms=20", [], |row| row.get::<_, String>(0)).unwrap(), "离线感想");
        assert_eq!(
            old.query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0))
                .unwrap(),
            1
        );
        assert_eq!(fs::read(&legacy).unwrap(), original);
        assert_eq!(fs::read(root.join("settings.json")).unwrap(), settings);
        drop(old);
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn retries_partial_publication_and_preserves_conflicting_files() {
        let (base, root, legacy) = fixture();
        let mut old = crate::open(&legacy).unwrap();
        crate::collect_manual_wanted(&mut old, "manual-1", "book", "一").unwrap();
        crate::collect_manual_wanted(&mut old, "manual-2", "book", "二").unwrap();
        drop(old);
        initialize(&root, &legacy).unwrap();
        fs::remove_file(root.join("library.json")).unwrap();
        fs::remove_file(root.join("works/2.json")).unwrap();
        let saved = fs::read(root.join("works/1.json")).unwrap();
        fs::write(root.join("works/someone.json"), b"private").unwrap();
        let error = initialize(&root, &legacy).unwrap_err().to_string();
        assert!(error.contains("someone.json"), "{error}");
        assert_eq!(
            fs::read(root.join("works/someone.json")).unwrap(),
            b"private"
        );
        assert!(!root.join("library.json").exists());
        fs::remove_file(root.join("works/someone.json")).unwrap();
        fs::write(root.join("works/1.json"), b"hand edited").unwrap();
        assert!(initialize(&root, &legacy).is_err());
        assert_eq!(fs::read(root.join("works/1.json")).unwrap(), b"hand edited");
        fs::write(root.join("works/1.json"), &saved).unwrap();
        initialize(&root, &legacy).unwrap();
        assert_eq!(fs::read(root.join("works/1.json")).unwrap(), saved);
        assert!(root.join("works/2.json").is_file());
        assert!(root.join("library.json").is_file());
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn refuses_silent_loss_of_an_orphaned_legacy_resource() {
        let (base, root, legacy) = fixture();
        let old = crate::open(&legacy).unwrap();
        old.execute_batch("PRAGMA foreign_keys=OFF;
            INSERT INTO assets(work_id,asset_key,role,media_type,content) VALUES(99,'cover','cover','image/jpeg',x'ffd8');").unwrap();
        drop(old);
        let original = fs::read(&legacy).unwrap();
        assert!(initialize(&root, &legacy).is_err());
        assert_eq!(fs::read(&legacy).unwrap(), original);
        assert!(!root.join("library.json").exists());
        assert!(!root.join("works").exists());
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn restores_a_cover_offline_and_rejects_a_damaged_backup() {
        let (base, backup, legacy) = fixture();
        let mut old = crate::open(&legacy).unwrap();
        let work = crate::source::SourceWork {
            source_id: "bangumi",
            source_name: "Bangumi",
            category: "book",
            title: "旧书",
            external_id: "8",
            snapshot: "{}",
        };
        let id = crate::source::collect_source(
            &mut old,
            &work,
            Some(("image/jpeg", &[255, 216, 255])),
            crate::ManualState::Wanted,
        )
        .unwrap();
        drop(old);
        initialize(&backup, &legacy).unwrap();
        fs::write(backup.join("settings.json"), "private settings").unwrap();
        let destination = base.join("restored");
        fs::create_dir(&destination).unwrap();
        assert_eq!(stage_restore(&backup, &destination).unwrap(), 1);
        assert!(!destination.join("settings.json").exists());
        assert_eq!(
            fs::read(destination.join("library.json")).unwrap(),
            fs::read(backup.join("library.json")).unwrap()
        );
        let library = super::super::Library::new(destination.clone(), legacy.clone())
            .load(None)
            .unwrap();
        let bytes: Vec<u8> = library
            .db
            .query_row("SELECT content FROM assets WHERE work_id=?1", [id], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(bytes, [255, 216, 255]);
        let failed = base.join("failed");
        fs::create_dir(&failed).unwrap();
        let asset = fs::read_dir(backup.join("assets"))
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        fs::write(&asset, "bad hash").unwrap();
        assert!(stage_restore(&backup, &failed).is_err());
        assert_eq!(fs::read_dir(&failed).unwrap().count(), 0);
        assert_eq!(fs::read(asset).unwrap(), b"bad hash");
        assert!(stage_restore(&base.join("missing"), &failed).is_err());
        assert!(!base.join("missing").exists());
        fs::remove_dir_all(base).unwrap();
    }
}
