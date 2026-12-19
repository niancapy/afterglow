use afterglow_store::{EventTime, ManualState, collect_manual_wanted, open, source::{collect_source, refresh_source, SourceWork}};
use std::path::Path;

#[test]
fn source_identity_snapshot_cover_and_round_commit_together() {
    let mut db = open(Path::new(":memory:")).unwrap();
    let manual = collect_manual_wanted(&mut db, "manual", "screen", "第一季").unwrap();
    let work = SourceWork { source_id: "bangumi", source_name: "Bangumi", category: "screen", external_id: "3864", title: "第一季", snapshot: r#"{"version_hint":"Season 1"}"# };
    let cover = Some(("image/png", &b"synthetic"[..]));
    let bad = ManualState::Completed { start: EventTime::Date("2026-01-02"), finish: EventTime::Date("2026-01-01") };
    assert!(collect_source(&mut db, &work, cover, bad).is_err());
    assert_eq!(db.query_row("SELECT count(*) FROM works", [], |row| row.get::<_, i64>(0)).unwrap(), 1);
    let id = collect_source(&mut db, &work, cover, ManualState::Active { start: EventTime::Instant(1000) }).unwrap();
    assert_ne!(id, manual);
    assert_eq!(id, collect_source(&mut db, &work, None, ManualState::Wanted).unwrap());
    let found: (i64,i64,Vec<u8>,String) = db.query_row("SELECT (SELECT count(*) FROM rounds),(SELECT count(*) FROM events),content,json_extract(source_snapshot_json,'$.version_hint') FROM works JOIN assets USING(work_id) WHERE work_id=?1", [id], |row| Ok((row.get(0)?,row.get(1)?,row.get(2)?,row.get(3)?))).unwrap();
    assert_eq!(found, (1,1,b"synthetic".to_vec(),"Season 1".to_owned()));
}

#[test]
fn refresh_checks_identity_and_commits_cover_and_metadata_together() {
    let mut db = open(Path::new(":memory:")).unwrap();
    let work = SourceWork { source_id: "weread", source_name: "微信读书", category: "book", external_id: "123", title: "旧书名", snapshot: "{}" };
    let id = collect_source(&mut db, &work, Some(("image/gif", b"first")), ManualState::Wanted).unwrap();
    let update = SourceWork { title: "新书名", ..work };
    let cover = Some(("image/jpeg", b"second".as_slice()));
    for wrong in [SourceWork { source_id: "douban", ..update }, SourceWork { category: "screen", ..update }, SourceWork { external_id: "456", ..update }] {
        assert!(refresh_source(&mut db, id, &wrong, cover).is_err());
    }
    assert!(refresh_source(&mut db, id, &update, Some(("image/jpeg", b""))).is_err());
    let read = |db: &rusqlite::Connection| -> (String, String, Vec<u8>) {
        db.query_row("SELECT title,media_type,content FROM works JOIN assets USING(work_id) WHERE work_id=?1 AND asset_key='cover'", [id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?))).unwrap()
    };
    assert_eq!(read(&db), ("旧书名".into(), "image/gif".into(), b"first".to_vec()));
    refresh_source(&mut db, id, &update, cover).unwrap();
    assert_eq!(read(&db), ("新书名".into(), "image/jpeg".into(), b"second".to_vec()));
}
