use afterglow_store::{EventTime, ManualState, add_note, collect_manual, open, record_progress,
    set_initial_goal, statistics::read_statistics};
use std::path::Path;

#[test]
fn earning_the_last_achievement_counts_once_on_its_own_day() {
    use afterglow_store::game;
    use serde_json::json;
    let mut db = open(Path::new(":memory:")).unwrap();
    let work = collect_manual(&mut db, "game", "game", "测试", ManualState::Active {start:EventTime::Unknown}).unwrap();
    for (event_id,unlocked,day) in [("clear",39,"2025-06-02"),("last",40,"2025-06-06")] {
        let change = json!({"round":{"round_id":1,"enabled":true,"unlocked":unlocked,"total":40,"cleared":true,"perfected":false}});
        game::save(&mut db,work,event_id,serde_json::from_value(change).unwrap()).unwrap();
        db.execute("UPDATE events SET occurred_at_ms=unixepoch(?1)*1000 WHERE event_id=?2",[day,event_id]).unwrap();
    }
    game::save(&mut db,work,"hours",serde_json::from_value(json!({"add_hours":"2"})).unwrap()).unwrap();
    let stats = read_statistics(&mut db,2025,Some("game"),"Asia/Shanghai").unwrap();
    assert_eq!(stats.days.len(),2);
    assert_eq!(stats.days["2025-06-02"].len(),1);
    assert_eq!(stats.days["2025-06-06"].len(),1);
    assert_eq!(stats.days["2025-06-06"][0].action,"全成就 · 成就 40 / 40");
    assert_eq!(stats.summary["game"].completed_rounds,0);
}

#[test]
fn local_midnight_date_precision_and_category_filter_match_daily_details() {
    let mut db = open(Path::new(":memory:")).unwrap();
    let book = collect_manual(&mut db, "book", "book", "跨年", ManualState::Wanted).unwrap();
    for (event, instant) in [("late", "2023-12-31T15:59:00Z"), ("early", "2023-12-31T16:01:00Z")] {
        add_note(&mut db, book, event, event).unwrap();
        db.execute("UPDATE events SET occurred_at_ms=unixepoch(?1)*1000 WHERE event_id=?2", [instant, event]).unwrap();
    }
    let film = collect_manual(&mut db, "film", "screen", "只补完成日期", ManualState::Completed {
        start: EventTime::Unknown, finish: EventTime::Date("2024-02-29"),
    }).unwrap();
    let stats = read_statistics(&mut db, 2024, None, "Asia/Shanghai").unwrap();
    assert_eq!(stats.days.len(), 2);
    assert_eq!(stats.days["2024-01-01"][0].work_id, book);
    assert_eq!(stats.days["2024-01-01"][0].note.as_deref(), Some("early"));
    assert_eq!(stats.days["2024-02-29"][0].work_id, film);
    assert_eq!(stats.days["2024-02-29"][0].action, "完成");
    assert_eq!(read_statistics(&mut db, 2024, Some("book"), "UTC").unwrap().days.len(), 0);
    assert_eq!(read_statistics(&mut db, 2023, Some("book"), "UTC").unwrap().days["2023-12-31"].len(), 2);
    assert_eq!(read_statistics(&mut db, 2023, None, "Asia/Shanghai").unwrap().days["2023-12-31"].len(), 1);
    assert_eq!(read_statistics(&mut db, 2024, Some("screen"), "Asia/Tokyo").unwrap().days["2024-02-29"].len(), 1);
    assert!(read_statistics(&mut db, 2025, None, "UTC").unwrap().days.is_empty());
    assert!(read_statistics(&mut db, 0, None, "Asia/Shanghai").is_err());
    assert!(read_statistics(&mut db, 2024, Some("other"), "UTC").is_err());
    assert!(read_statistics(&mut db, 2024, None, "invalid").is_err());
}

#[test]
fn reaching_goal_counts_once_and_archiving_preserves_completion_totals() {
    let mut db = open(Path::new(":memory:")).unwrap();
    let book = collect_manual(&mut db, "book", "book", "验收用书", ManualState::Active {
        start: EventTime::Date("2024-06-08"),
    }).unwrap();
    let round = db.query_row("SELECT round_id FROM rounds WHERE work_id=?1", [book], |row| row.get(0)).unwrap();
    set_initial_goal(&mut db, round, "章", Some("9")).unwrap();
    record_progress(&mut db, round, "end", "9").unwrap();
    db.execute("UPDATE events SET occurred_at_ms=unixepoch('2024-06-08T02:00:00Z')*1000 WHERE event_id='end'", []).unwrap();
    db.execute_batch("UPDATE works SET archived_at_ms=1717812000000;
        INSERT INTO events(event_id,work_id,round_id,event_order,kind,time_precision,occurred_at_ms,submitted_at_ms)
        VALUES('arch',1,1,3,'archive','instant',1717812000000,1717812000000)").unwrap();
    let stats = read_statistics(&mut db, 2024, None, "Asia/Shanghai").unwrap();
    assert_eq!(stats.days["2024-06-08"].len(), 2);
    assert_eq!(stats.days["2024-06-08"][1].action, "推进并完成");
    assert_eq!(stats.summary["book"].completed, 1);
    assert_eq!(stats.summary["book"].completed_rounds, 1);
}

#[test]
fn restoring_and_changing_settings_add_nothing_while_resume_and_restart_each_count_once() {
    use afterglow_store::{ProgressChoice, change_progress};
    let mut db = open(Path::new(":memory:")).unwrap();
    collect_manual(&mut db, "game", "game", "归档后继续", ManualState::Active { start: EventTime::Unknown }).unwrap();
    set_initial_goal(&mut db, 1, "关", None).unwrap();
    record_progress(&mut db, 1, "level", "1").unwrap();
    change_progress(&mut db, 1, ProgressChoice::Disable).unwrap();
    change_progress(&mut db, 1, ProgressChoice::Continue).unwrap();
    change_progress(&mut db, 1, ProgressChoice::Disable).unwrap();
    let next = change_progress(&mut db, 1, ProgressChoice::Restart("again")).unwrap();
    assert_eq!(next, change_progress(&mut db, 1, ProgressChoice::Restart("again")).unwrap());
    db.execute_batch("INSERT INTO events(event_id,work_id,round_id,event_order,kind,time_precision,occurred_at_ms,submitted_at_ms)
        VALUES('arch',1,2,4,'archive','instant',4,4),('restore',1,2,5,'restore','instant',5,5),('resume',1,2,6,'resume','instant',6,6);
        UPDATE events SET occurred_at_ms=unixepoch('2025-05-07T10:00:00Z')*1000+event_order WHERE time_precision='instant'").unwrap();
    let stats = read_statistics(&mut db, 2025, Some("game"), "Asia/Shanghai").unwrap();
    let actions: Vec<_> = stats.days["2025-05-07"].iter().map(|entry| entry.action.as_str()).collect();
    assert_eq!(actions, ["推进", "重开", "继续"]);
    assert_eq!(stats.summary["game"].active, 1);
}
