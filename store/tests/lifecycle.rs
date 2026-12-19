use afterglow_store::{collect_manual_wanted, open, read_round, record_progress, set_initial_goal,
    lifecycle::{act, Action}, statistics::read_statistics};
use std::path::Path;

#[test]
fn archived_wanted_restart_resume_and_finish_keep_one_work() {
    let mut db = open(Path::new(":memory:")).unwrap();
    let work = collect_manual_wanted(&mut db, "book", "book", "两次读完").unwrap();
    act(&mut db, work, None, "archive-wanted", Action::Archive).unwrap();
    assert_eq!(read_statistics(&mut db, 2025, None, "UTC").unwrap().summary["book"].wanted, 0);
    act(&mut db, work, None, "start", Action::StartArchived).unwrap();
    let first = 1;
    set_initial_goal(&mut db, first, "章", Some("9")).unwrap();
    record_progress(&mut db, first, "progress", "3").unwrap();
    act(&mut db, work, Some(first), "archive", Action::Archive).unwrap();
    act(&mut db, work, Some(first), "restore", Action::Restore).unwrap();
    assert!(record_progress(&mut db, first, "paused", "4").is_err());
    act(&mut db, work, Some(first), "resume", Action::Resume).unwrap();
    assert_eq!(read_round(&db, first).unwrap().position_scaled, 30);
    act(&mut db, work, Some(first), "archive2", Action::Archive).unwrap();
    act(&mut db, work, Some(first), "restart", Action::Restart {position:"30", target:Some("90")}).unwrap();
    let next = 2;
    assert_eq!(read_round(&db, first).unwrap().outcome, "stopped");
    assert_eq!(read_round(&db, next).unwrap().position_scaled, 0);
    assert!(act(&mut db, work, Some(next), "stale", Action::Finish {position:"0",target:Some("80")}).is_err());
    for _ in 0..2 { act(&mut db, work, Some(next), "end", Action::Finish {position:"0",target:Some("90")}).unwrap(); }
    assert_eq!(read_round(&db, next).unwrap().position_scaled, 90);
    assert!(act(&mut db, work, Some(next), "archive-finished", Action::Archive).is_err());
    let last = afterglow_store::start_round(&mut db, work, Some(next), "second-pass").unwrap();
    assert_eq!(read_statistics(&mut db, 2025, None, "UTC").unwrap().summary["book"].completed, 1);
    act(&mut db, work, Some(last), "archive-second", Action::Archive).unwrap();
    let counts = &read_statistics(&mut db, 2025, None, "UTC").unwrap().summary["book"];
    assert_eq!((counts.active, counts.completed, counts.completed_rounds), (0, 1, 1));
    act(&mut db, work, Some(last), "resume-second", Action::Resume).unwrap();
    set_initial_goal(&mut db, last, "章", None).unwrap();
    record_progress(&mut db, last, "step", "4").unwrap();
    act(&mut db, work, Some(last), "end2", Action::Finish {position:"40", target:None}).unwrap();
    assert_eq!(read_round(&db, last).unwrap().target_scaled, Some(40));
    db.execute("UPDATE events SET occurred_at_ms=unixepoch('2025-06-01')*1000", []).unwrap();
    let stats = read_statistics(&mut db, 2025, None, "UTC").unwrap();
    assert_eq!(stats.summary["book"].completed_works, 1);
    assert_eq!(stats.summary["book"].completed_rounds, 2);
    assert_eq!(stats.days["2025-06-01"].len(), 9);
}
