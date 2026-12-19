use afterglow_store::{ProgressChoice, change_progress, open, read_round};
use rusqlite::Connection;
use std::{env, fs, path::Path, process::Command};

fn count(db: &Connection, sql: &str) -> i64 {
    db.query_row(sql, [], |row| row.get(0)).unwrap()
}

fn seed(db: &Connection, ongoing: bool) {
    db.execute_batch("INSERT INTO works(work_id,category,title,creation_request_id,created_at_ms) VALUES(1,'screen','测试剧','work-1',1);
        INSERT INTO rounds VALUES(1,1,1,'open','fixed','集',120);
        INSERT INTO events(event_id,work_id,round_id,event_order,kind,time_precision,occurred_at_ms,submitted_at_ms,position_scaled,note_text) VALUES
        ('start-1',1,1,1,'start','instant',1,1,NULL,NULL),
        ('progress-1',1,1,2,'progress','instant',2,2,50,NULL),
        ('note-1',1,1,3,'note','instant',3,3,NULL,'第五集感想');").unwrap();
    if ongoing {
        db.execute("UPDATE rounds SET progress_mode='ongoing', target_scaled=NULL", []).unwrap();
    }
}

fn phase(path: &Path, step: &str, restart: bool, ongoing: bool) {
    let mut db = open(path).unwrap();
    let mode = if ongoing { "ongoing" } else { "fixed" };
    let target = if ongoing { None } else { Some(120) };
    match step {
        "close" => {
            seed(&db, ongoing);
            change_progress(&mut db, 1, ProgressChoice::Disable).unwrap();
        }
        "choose" => {
            let closed = read_round(&db, 1).unwrap();
            assert_eq!((closed.mode.as_str(), closed.position_scaled, closed.target_scaled), ("off", 50, target));
            assert_eq!(count(&db, "SELECT count(*) FROM events"), 3);
            if restart {
                db.execute_batch("CREATE TEMP TRIGGER fail BEFORE INSERT ON events WHEN NEW.kind='restart' BEGIN SELECT RAISE(ABORT,'interrupted'); END").unwrap();
                assert!(change_progress(&mut db, 1, ProgressChoice::Restart("restart-1")).is_err());
                assert_eq!(read_round(&db, 1).unwrap().outcome, "open");
                assert_eq!(count(&db, "SELECT count(*) FROM rounds"), 1);
                db.execute_batch("DROP TRIGGER fail").unwrap();
                assert_eq!(change_progress(&mut db, 1, ProgressChoice::Restart("restart-1")).unwrap(), 2);
            } else {
                assert_eq!(change_progress(&mut db, 1, ProgressChoice::Continue).unwrap(), 1);
            }
        }
        "verify" => {
            let old = read_round(&db, 1).unwrap();
            assert_eq!((old.position_scaled, old.unit.as_deref(), old.target_scaled), (50, Some("集"), target));
            assert_eq!(count(&db, "SELECT count(*) FROM events WHERE round_id=1 AND note_text='第五集感想'"), 1);
            if restart {
                assert_eq!(old.outcome, "stopped");
                assert_eq!(change_progress(&mut db, 1, ProgressChoice::Restart("restart-1")).unwrap(), 2);
                let new = read_round(&db, 2).unwrap();
                assert_eq!((new.outcome.as_str(), new.mode.as_str(), new.position_scaled, new.target_scaled), ("open", mode, 0, target));
                assert_eq!(count(&db, "SELECT count(*) FROM events WHERE round_id=2 AND replaced_round_id=1 AND kind='restart' AND time_precision='instant'"), 1);
                assert_eq!(count(&db, "SELECT count(*) FROM events"), 4);
            } else {
                assert_eq!((old.outcome.as_str(), old.mode.as_str()), ("open", mode));
                assert_eq!(count(&db, "SELECT count(*) FROM events"), 3);
                assert_eq!(count(&db, "SELECT count(*) FROM rounds"), 1);
            }
            let (active_id, next_position) = if restart { (2, 10) } else { (1, 60) };
            assert_eq!(next_position - read_round(&db, active_id).unwrap().position_scaled, 10);
            db.execute("INSERT INTO events(event_id,work_id,round_id,event_order,kind,time_precision,occurred_at_ms,submitted_at_ms,position_scaled)
                SELECT 'next-progress',1,?1,MAX(event_order)+1,'progress','instant',unixepoch()*1000+1000,unixepoch()*1000+1000,?2 FROM events WHERE work_id=1", [active_id,next_position]).unwrap();
        }
        "verify_next" => {
            let (active_id, position) = if restart { (2, 10) } else { (1, 60) };
            assert_eq!(read_round(&db, active_id).unwrap().position_scaled, position);
            if restart { assert_eq!(read_round(&db, 1).unwrap().position_scaled, 50); }
        }
        _ => unreachable!(),
    }
}

fn scenario(name: &str, restart: bool, ongoing: bool) {
    if let Some(path) = env::var_os("AFTERGLOW_TEST_DB") {
        phase(Path::new(&path), &env::var("AFTERGLOW_TEST_STEP").unwrap(), restart, ongoing);
        return;
    }
    let dir = env::temp_dir().join(format!("afterglow-{}-{name}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    for step in ["close", "choose", "verify", "verify_next"] {
        let output = Command::new(env::current_exe().unwrap()).args(["--exact", name, "--nocapture"])
            .env("AFTERGLOW_TEST_DB", dir.join("library.sqlite")).env("AFTERGLOW_TEST_STEP", step).output().unwrap();
        assert!(output.status.success(), "{step}: {}", String::from_utf8_lossy(&output.stderr));
    }
    fs::remove_file(dir.join("library.sqlite")).unwrap();
    fs::remove_dir(dir).unwrap();
}

#[test]
fn continue_fixed() { scenario("continue_fixed", false, false); }
#[test]
fn continue_ongoing() { scenario("continue_ongoing", false, true); }
#[test]
fn restart_fixed() { scenario("restart_fixed", true, false); }
#[test]
fn restart_ongoing() { scenario("restart_ongoing", true, true); }
