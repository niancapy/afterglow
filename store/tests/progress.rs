use afterglow_store::{collect_manual_wanted, open, read_round, record_progress, set_initial_goal, start_round};

#[test]
fn ongoing_game_time_is_exact_and_paused_rounds_reject_progress() {
    let mut db = open(std::path::Path::new(":memory:")).unwrap();
    let work = collect_manual_wanted(&mut db, "game", "game", "计时").unwrap();
    let round = start_round(&mut db, work, None, "start").unwrap();
    set_initial_goal(&mut db, round, "成就", None).unwrap();
    assert!(record_progress(&mut db, round, "play", "1.5").is_err());
    set_initial_goal(&mut db, round, "小时", None).unwrap();
    assert!(record_progress(&mut db, round, "play", "1.55").is_err());
    record_progress(&mut db, round, "play", "1.5").unwrap();
    db.execute_batch("INSERT INTO events(event_id,work_id,round_id,event_order,kind,time_precision,occurred_at_ms,submitted_at_ms)
        SELECT 'pause',work_id,round_id,3,'archive','instant',occurred_at_ms,submitted_at_ms FROM events WHERE event_id='play'").unwrap();
    assert!(record_progress(&mut db, round, "paused", "2").is_err());
    assert_eq!(read_round(&db, round).unwrap().position_scaled, 15);
}

#[test]
fn nine_chapters_survive_reopen_and_complete_once() {
    let path = std::env::temp_dir().join(format!("afterglow-progress-{}.sqlite", std::process::id()));
    let mut db = open(&path).unwrap();
    let work = collect_manual_wanted(&mut db, "book", "book", "九章").unwrap();
    let round = start_round(&mut db, work, None, "start").unwrap();
    assert_eq!(start_round(&mut db, work, None, "start").unwrap(), round);
    assert!(start_round(&mut db, work, None, "other").is_err());
    assert!(set_initial_goal(&mut db, round, "章", Some("1.5")).is_err());
    set_initial_goal(&mut db, round, "章", Some("9")).unwrap();
    record_progress(&mut db, round, "first", "3").unwrap();
    record_progress(&mut db, round, "equal", "3").unwrap();
    assert!(set_initial_goal(&mut db, round, "页", None).is_err());
    for invalid in ["2", "10", "3.5", "-1", "1e4", "922337203685477581"] {
        assert!(record_progress(&mut db, round, "bad", invalid).is_err());
    }
    drop(db);
    let mut db = open(&path).unwrap();
    assert_eq!(read_round(&db, round).unwrap().position_scaled, 30);
    record_progress(&mut db, round, "next", "7").unwrap();
    record_progress(&mut db, round, "last", "9").unwrap();
    record_progress(&mut db, round, "last", "9").unwrap();
    assert_eq!(read_round(&db, round).unwrap().outcome, "completed");
    let counts: (i64, i64) = db.query_row("SELECT count(*),count(completion_kind) FROM events WHERE kind='progress'", [], |row| Ok((row.get(0)?,row.get(1)?))).unwrap();
    assert_eq!(counts, (3, 1));
    assert!(start_round(&mut db, work, None, "stale").is_err());
    let second = start_round(&mut db, work, Some(round), "second").unwrap();
    assert_eq!(read_round(&db, second).unwrap().position_scaled, 0);
    drop(db);
    std::fs::remove_file(path).unwrap();
}
