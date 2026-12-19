use afterglow_store::{add_note, collect_manual_wanted, open};
use std::path::Path;

#[test]
fn manual_collection_uses_request_identity_without_creating_a_round() {
    let mut db = open(Path::new(":memory:")).unwrap();
    let first = collect_manual_wanted(&mut db, "first", "book", "  三体  ").unwrap();
    assert_eq!(first, collect_manual_wanted(&mut db, "first", "book", "三体").unwrap());
    assert_ne!(first, collect_manual_wanted(&mut db, "second", "book", "三体").unwrap());
    assert!(collect_manual_wanted(&mut db, "\t", "game", "游戏").is_err());
    assert!(collect_manual_wanted(&mut db, "invalid", "screen", "　\n").is_err());
    assert!(collect_manual_wanted(&mut db, "invalid", "other", "标题").is_err());
    let counts: (i64, i64, i64) = db.query_row(
        "SELECT (SELECT count(*) FROM works WHERE title='三体'), (SELECT count(*) FROM rounds), (SELECT count(*) FROM events)",
        [], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    ).unwrap();
    assert_eq!(counts, (2, 0, 0));
}

#[test]
fn notes_keep_their_original_owner_on_retry_and_after_restart() {
    let dir = std::env::temp_dir().join(format!("afterglow-manual-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join("library.sqlite");
    let mut db = open(&path).unwrap();
    let work = collect_manual_wanted(&mut db, "book", "book", "三体").unwrap();
    let other = collect_manual_wanted(&mut db, "film", "screen", "三体").unwrap();
    assert_eq!(add_note(&mut db, work, "before", "  想读  ").unwrap(), None);
    db.execute("INSERT INTO rounds(work_id,round_id,round_order,outcome,progress_mode) VALUES(?1,5,1,'open','off')", [work]).unwrap();
    db.execute("INSERT INTO events(event_id,work_id,round_id,event_order,kind,time_precision,submitted_at_ms) VALUES('start',?1,5,2,'start','unknown',1)", [work]).unwrap();
    assert_eq!(add_note(&mut db, work, "reading", "同感").unwrap(), Some(5));
    db.execute("UPDATE rounds SET outcome='completed' WHERE round_id=5", []).unwrap();
    db.execute("INSERT INTO events(event_id,work_id,round_id,event_order,kind,time_precision,submitted_at_ms,completion_kind) VALUES('finish',?1,5,4,'finish','unknown',CAST(unixepoch('subsec')*1000 AS INTEGER),'manual')", [work]).unwrap();
    db.execute("UPDATE works SET archived_at_ms=CAST(unixepoch('subsec')*1000 AS INTEGER) WHERE work_id=?1", [work]).unwrap();
    db.execute("INSERT INTO events(event_id,work_id,round_id,event_order,kind,time_precision,occurred_at_ms,submitted_at_ms) SELECT 'archive',work_id,5,5,'archive','instant',archived_at_ms,archived_at_ms FROM works WHERE work_id=?1", [work]).unwrap();
    assert_eq!(add_note(&mut db, work, "archived", "同感").unwrap(), Some(5));
    drop(db);
    let mut db = open(&path).unwrap();
    assert_eq!(collect_manual_wanted(&mut db, "book", "book", "三体").unwrap(), work);
    db.execute("UPDATE works SET archived_at_ms=NULL WHERE work_id=?1", [work]).unwrap();
    db.execute("INSERT INTO rounds(work_id,round_id,round_order,outcome,progress_mode) VALUES(?1,3,2,'open','off')", [work]).unwrap();
    db.execute("INSERT INTO events(event_id,work_id,round_id,event_order,kind,time_precision,submitted_at_ms) VALUES('start-again',?1,3,8,'start','unknown',CAST(unixepoch('subsec')*1000 AS INTEGER))", [work]).unwrap();
    assert_eq!(add_note(&mut db, work, "again", "二刷").unwrap(), Some(3));
    assert_eq!(add_note(&mut db, work, "reading", "同感").unwrap(), Some(5));
    assert_eq!(add_note(&mut db, work, "before", "想读").unwrap(), None);
    assert!(add_note(&mut db, other, "before", "想读").is_err());
    assert!(add_note(&mut db, work, "before", "改写").is_err());
    assert!(add_note(&mut db, work, "start", "同感").is_err());
    assert!(add_note(&mut db, work, "empty", "　\n").is_err());
    assert!(add_note(&mut db, 999, "missing", "同感").is_err());
    let mut query = db.prepare("SELECT round_id, note_text FROM events WHERE kind='note' AND time_precision='instant' AND occurred_at_ms=submitted_at_ms ORDER BY event_order").unwrap();
    let notes: Vec<(Option<i64>, String)> = query.query_map([], |row| Ok((row.get(0)?, row.get(1)?))).unwrap().collect::<rusqlite::Result<_>>().unwrap();
    assert_eq!(notes, [(None, "想读".into()), (Some(5), "同感".into()), (Some(5), "同感".into()), (Some(3), "二刷".into())]);
    drop(query);
    drop(db);
    std::fs::remove_file(path).unwrap();
    std::fs::remove_dir(dir).unwrap();
}
