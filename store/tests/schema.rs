use afterglow_store::open;
use rusqlite::Connection;
use std::{env, fs, path::{Path, PathBuf}};

fn legacy(name: &str) -> PathBuf {
    let path = env::temp_dir().join(format!("afterglow-schema-{}-{name}.sqlite", std::process::id()));
    let db = Connection::open(&path).unwrap();
    db.execute_batch(include_str!("fixtures/v1.sql")).unwrap();
    db.pragma_update(None, "application_id", i32::from_be_bytes(*b"AGLW")).unwrap();
    db.execute_batch("PRAGMA user_version=1;
        INSERT INTO works VALUES(7,'book','旧书','manual-7',10,40);
        INSERT INTO rounds VALUES(9,7,1,'completed','off',NULL,NULL);
        INSERT INTO events(event_id,work_id,round_id,event_order,kind,time_precision,submitted_at_ms,occurred_on,note_text,occurred_at_ms) VALUES
        ('start',7,9,1,'start','unknown',20,NULL,NULL,NULL),('finish',7,9,2,'finish','date',30,'2024-02-29',NULL,NULL),
        ('note',7,9,3,'note','instant',40,NULL,'保留',40);").unwrap();
    path
}

#[test]
fn upgrade_preserves_event_identity_dates_and_notes() {
    let path = legacy("valid");
    for _ in 0..2 {
        let db = open(&path).unwrap();
        let version: i64 = db.query_row("PRAGMA user_version", [], |row| row.get(0)).unwrap();
        assert_eq!(version, 3);
        let count: i64 = db.query_row("SELECT count(*) FROM events JOIN rounds USING(round_id,work_id) JOIN works USING(work_id)
            WHERE work_id=7 AND round_id=9 AND creation_request_id='manual-7' AND archived_at_ms=40 AND outcome='completed' AND
            ((event_id='start' AND time_precision='unknown') OR (event_id='finish' AND completion_kind='manual' AND occurred_on='2024-02-29') OR
            (event_id='note' AND note_text='保留'))", [], |row| row.get(0)).unwrap();
        assert_eq!(count, 3);
    }
    fs::remove_file(path).unwrap();
}

#[test]
fn invalid_legacy_rows_leave_original_database_readable() {
    let path = legacy("invalid");
    Connection::open(&path).unwrap().execute("UPDATE events SET occurred_on='2023-02-29' WHERE kind='finish'", []).unwrap();
    assert!(open(&path).is_err());
    let db = Connection::open(&path).unwrap();
    assert_eq!(db.query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0)).unwrap(), 1);
    assert_eq!(db.query_row("SELECT note_text FROM events WHERE event_id='note'", [], |row| row.get::<_, String>(0)).unwrap(), "保留");
    drop(db);
    fs::remove_file(path).unwrap();
}

#[test]
fn external_identity_and_resources_are_scoped_to_the_work() {
    let db = open(Path::new(":memory:")).unwrap();
    let insert = "INSERT INTO works(category,title,created_at_ms,source_id,external_id,source_name,source_snapshot_json,snapshot_at_ms)
        VALUES(?1,'同名',1,?2,'001','来源','{}',2)";
    db.execute(insert, ["book", "a"]).unwrap();
    assert!(db.execute(insert, ["book", "a"]).is_err());
    db.execute(insert, ["book", "b"]).unwrap();
    db.execute(insert, ["screen", "a"]).unwrap();
    assert!(db.execute("UPDATE works SET creation_request_id='manual' WHERE work_id=1", []).is_err());
    assert!(db.execute("UPDATE works SET source_snapshot_json='[]' WHERE work_id=1", []).is_err());
    assert!(db.execute("UPDATE works SET source_id=NULL WHERE work_id=1", []).is_err());
    let asset = "INSERT INTO assets(work_id,asset_key,role,media_type,content) VALUES(?1,?2,?3,'image/jpeg',x'ff')";
    db.execute(asset, (1, "cover", "cover")).unwrap();
    db.execute(asset, (2, "cover", "cover")).unwrap();
    assert!(db.execute(asset, (1, "cover", "cover")).is_err());
    assert!(db.execute(asset, (1, "page", "cover")).is_err());
    assert!(db.execute(asset, (99, "page", "illustration")).is_err());
    assert!(db.execute("UPDATE assets SET content=x''", []).is_err());
}
