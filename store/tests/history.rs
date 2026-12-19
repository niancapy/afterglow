use afterglow_store::{collect_manual, open, EventTime::*, ManualState::*};
use std::path::Path;

#[test]
fn game_saves_time_once_and_tracks_milestones_per_round() {
    use afterglow_store::{game, start_round};
    use serde_json::json;
    let mut db = open(Path::new(":memory:")).unwrap();
    let work = collect_manual(&mut db, "game", "game", "测试", Active { start: Unknown }).unwrap();
    let mut save = |key, payload| game::save(&mut db, work, key, serde_json::from_value(payload).unwrap());
    let round = |unlocked, perfected, confirm_fill| json!({"round_id":1,"enabled":true,"unlocked":unlocked,"total":40,"cleared":false,"perfected":perfected,"confirm_fill":confirm_fill});
    let first = json!({"add_hours":"48.5","platforms":["PC","Nintendo Switch"],"round":round(28,false,false)});
    save("first", first.clone()).unwrap();
    save("first", first).unwrap();
    assert!(save("first", json!({"add_hours":"2"})).is_err());
    assert!(save("cancel", json!({"add_hours":"9","round":round(28,true,false)})).is_err());
    save("last", json!({"add_hours":"2","round":round(40,false,false)})).unwrap();
    let record = game::read(&db, work).unwrap();
    assert_eq!(record.hours_scaled.as_deref(), Some("505"));
    assert_eq!(record.platforms, ["PC", "Nintendo Switch"]);
    assert!(record.rounds[&1].perfected);
    assert!(!record.rounds[&1].cleared);
    assert_eq!(db.query_row("SELECT count(*) FROM events WHERE kind='game'", [], |row| row.get::<_, i64>(0)).unwrap(), 2);
    assert_eq!(afterglow_store::read_round(&db, 1).unwrap().outcome,"open");
    assert!(start_round(&mut db,work,Some(1),"early").is_err());
    afterglow_store::lifecycle::act(&mut db,work,Some(1),"finish",afterglow_store::lifecycle::Action::Finish { position:"0",target:None }).unwrap();
    game::save(&mut db,work,"after-finish",serde_json::from_value(json!({"add_hours":"2"})).unwrap()).unwrap();
    let second = start_round(&mut db,work,Some(1),"second").unwrap();
    let record = game::read(&db,work).unwrap();
    assert_eq!(record.hours_scaled.as_deref(),Some("525"));
    assert!(record.rounds[&1].perfected);
    assert!(!record.rounds[&second].enabled);
    assert!(!record.rounds[&second].perfected);
    assert!(game::save(&mut db,work,"stale",serde_json::from_value(json!({"round":round(40,true,false)})).unwrap()).is_err());
}

#[test]
fn legacy_hours_use_a_single_explicit_baseline_and_checked_addition() {
    use afterglow_store::{game, record_progress, set_initial_goal};
    use serde_json::json;
    let mut db = open(Path::new(":memory:")).unwrap();
    let work = collect_manual(&mut db,"g","game","旧游戏",Active {start: Unknown}).unwrap();
    set_initial_goal(&mut db,1,"小时",None).unwrap();
    record_progress(&mut db,1,"two","2").unwrap();
    record_progress(&mut db,1,"three","3.5").unwrap();
    assert!(game::read(&db,work).unwrap().needs_initial_hours);
    let mut save = |id,payload| game::save(&mut db,work,id,serde_json::from_value(payload).unwrap());
    assert!(save("no-baseline",json!({"add_hours":"2"})).is_err());
    save("initial",json!({"initial_hours":"3.5"})).unwrap();
    assert!(save("reset",json!({"initial_hours":"7"})).is_err());
    for value in ["0","-1","0.11","922337203685477580.7"] {
        assert!(save("invalid",json!({"add_hours":value})).is_err());
    }
    save("continue",json!({"add_hours":"1.5"})).unwrap();
    assert_eq!(game::read(&db,work).unwrap().hours_scaled.as_deref(),Some("50"));
    assert_eq!(afterglow_store::read_round(&db,1).unwrap().position_scaled,35);
}

#[test]
fn hidden_achievement_counts_need_confirmation_before_filling() {
    use afterglow_store::game;
    use serde_json::json;
    let mut db = open(Path::new(":memory:")).unwrap();
    let work = collect_manual(&mut db,"g","game","成就",Active {start: Unknown}).unwrap();
    let mut save = |id, enabled, unlocked, perfected, confirm_fill| game::save(&mut db,work,id,serde_json::from_value(json!({
        "round":{"round_id":1,"enabled":enabled,"unlocked":unlocked,"total":40,"cleared":false,"perfected":perfected,"confirm_fill":confirm_fill}
    })).unwrap());
    save("count",true,28,false,false).unwrap();
    save("hide",false,0,false,false).unwrap();
    assert!(save("all",false,0,true,false).is_err());
    save("all",false,0,true,true).unwrap();
    save("show",true,40,true,false).unwrap();
    let round = &game::read(&db,work).unwrap().rounds[&1];
    assert!(round.enabled && round.perfected && !round.cleared);
    assert_eq!(round.unlocked,40);
    assert_eq!(db.query_row("SELECT count(*) FROM game_events",[],|row| row.get::<_,i64>(0)).unwrap(),2);
}

#[test]
fn clock_rollback_cannot_finish_or_advance_before_a_game_milestone() {
    use afterglow_store::{game, lifecycle::{act, Action}, record_progress, set_initial_goal};
    let mut db = open(Path::new(":memory:")).unwrap();
    let work = collect_manual(&mut db,"g","game","倒拨",Active {start: Unknown}).unwrap();
    set_initial_goal(&mut db,1,"关",None).unwrap();
    game::save(&mut db,work,"clear",serde_json::from_value(serde_json::json!({
        "round":{"round_id":1,"enabled":false,"unlocked":0,"cleared":true,"perfected":false}
    })).unwrap()).unwrap();
    db.execute("UPDATE events SET occurred_at_ms=occurred_at_ms+86400000 WHERE event_id='clear'",[]).unwrap();
    assert!(record_progress(&mut db,1,"level","1").is_err());
    assert!(act(&mut db,work,Some(1),"finish",Action::Finish {position:"0",target:None}).is_err());
    assert_eq!(afterglow_store::read_round(&db,1).unwrap().outcome,"open");
}

#[test]
fn unknown_start_and_date_only_finish_survive_retry() {
    let mut db = open(Path::new(":memory:")).unwrap();
    let state = Completed { start: Unknown, finish: Date("2024-02-29") };
    let work = collect_manual(&mut db, "one", "book", "三体", state).unwrap();
    assert_eq!(collect_manual(&mut db, "one", "book", "三体", state).unwrap(), work);
    let mut stmt = db.prepare("SELECT outcome,kind,time_precision,occurred_at_ms,occurred_on,completion_kind,submitted_at_ms=created_at_ms
        FROM events JOIN rounds USING(round_id,work_id) JOIN works USING(work_id) ORDER BY event_order").unwrap();
    let rows: Vec<_> = stmt.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, String>(2)?,
        row.get::<_, Option<i64>>(3)?, row.get::<_, Option<String>>(4)?, row.get::<_, Option<String>>(5)?, row.get::<_, bool>(6)?)))
        .unwrap().collect::<rusqlite::Result<_>>().unwrap();
    assert_eq!(rows, [("completed".into(),"start".into(),"unknown".into(),None,None,None,true),
        ("completed".into(),"finish".into(),"date".into(),None,Some("2024-02-29".into()),Some("manual".into()),true)]);
}

#[test]
fn precision_and_order_are_checked_before_saving_the_collection() {
    let mut db = open(Path::new(":memory:")).unwrap();
    let midnight = 57_600_000;
    for (start, finish) in [(Date("1970-01-02"), Instant(midnight - 1)), (Instant(midnight), Date("1970-01-01")),
        (Instant(2), Instant(1)), (Date("2024-02-02"), Date("2024-02-01")), (Unknown, Date("2024-02-30"))] {
        assert!(collect_manual(&mut db, "invalid", "screen", "测试", Completed {start, finish}).is_err());
    }
    assert_eq!(db.query_row("SELECT count(*) FROM works", [], |row| row.get::<_, i64>(0)).unwrap(), 0);
    collect_manual(&mut db, "same-day", "game", "测试", Completed {start: Date("1970-01-02"), finish: Instant(midnight)}).unwrap();
    collect_manual(&mut db, "open", "screen", "测试", Active {start: Instant(midnight)}).unwrap();
    assert_eq!(db.query_row("SELECT count(*) FROM events JOIN rounds USING(round_id) WHERE outcome='open' AND kind='start' AND occurred_at_ms=?1", [midnight], |row| row.get::<_, i64>(0)).unwrap(), 1);
}
