
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use std::{error::Error, path::Path};

pub type Result<T> = std::result::Result<T, Box<dyn Error + Send + Sync>>;

mod manual;
mod progress;
pub mod game;
pub mod json;
pub mod lifecycle;
pub mod source;
pub mod statistics;
pub use json::import;
pub use progress::{start_round, set_initial_goal, record_progress};
pub use manual::{EventTime, ManualState, add_note, collect_manual, collect_manual_wanted};

const SCHEMA: &str = include_str!("schema.sql");

fn upgrade(tx: &rusqlite::Transaction<'_>, version: i64) -> Result<()> {
    tx.execute_batch("ATTACH DATABASE '' AS draft")?;
    tx.execute_batch(&SCHEMA.replace("main.", "draft."))?;
    if version == 1 {
        tx.execute_batch(include_str!("upgrade_v1.sql"))?;
    } else {
        tx.execute_batch("INSERT INTO draft.works SELECT * FROM main.works;
            INSERT INTO draft.rounds SELECT * FROM main.rounds;
            INSERT INTO draft.events SELECT * FROM main.events;
            INSERT INTO draft.assets SELECT * FROM main.assets;
            DROP TABLE main.assets;")?;
    }
    let inconsistent: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM draft.rounds r WHERE
           NOT EXISTS(SELECT 1 FROM draft.events WHERE round_id=r.round_id AND kind IN ('start','restart')) OR
           (outcome='completed') <> EXISTS(SELECT 1 FROM draft.events WHERE round_id=r.round_id AND completion_kind IS NOT NULL) OR
           (outcome='stopped') <> EXISTS(SELECT 1 FROM draft.events WHERE replaced_round_id=r.round_id))",
        [], |row| row.get(0),
    )?;
    if inconsistent {
        return Err("旧库轮次与历史事件不一致，无法升级".into());
    }
    tx.execute_batch("DROP TABLE main.events; DROP TABLE main.rounds; DROP TABLE main.works;")?;
    tx.execute_batch(SCHEMA)?;
    tx.execute_batch("INSERT INTO main.works SELECT * FROM draft.works;
        INSERT INTO main.rounds SELECT * FROM draft.rounds;
        INSERT INTO main.events SELECT * FROM draft.events;
        INSERT INTO main.assets SELECT * FROM draft.assets;")?;
    Ok(())
}

pub fn open(path: &Path) -> Result<Connection> {
    prepare(Connection::open(path)?)
}

fn prepare(mut db: Connection) -> Result<Connection> {
    db.execute_batch("PRAGMA foreign_keys=ON")?;
    if !db.query_row("PRAGMA foreign_keys", [], |row| row.get::<_, bool>(0))? {
        return Err("无法启用外键".into());
    }
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let (application, version): (i64,i64) = tx.query_row("SELECT application_id,user_version FROM pragma_application_id,pragma_user_version", [], |row| Ok((row.get(0)?,row.get(1)?)))?;
    let app_id = i64::from(u32::from_be_bytes(*b"AGLW"));
    if application == 0 && version == 0 && !tx.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_schema)", [], |row| row.get::<_,bool>(0))? {
        tx.execute_batch(SCHEMA)?;
        tx.pragma_update(None,"application_id",app_id)?;
        tx.pragma_update(None,"user_version",3)?;
    } else if application == app_id && matches!(version,1|2) {
        upgrade(&tx,version)?;
        tx.pragma_update(None,"user_version",3)?;
    } else if application != app_id || version != 3 {
        return Err("无法打开其他应用或不兼容版本的数据库".into());
    }
    tx.commit()?;
    if application == app_id && matches!(version,1|2) {
        db.execute_batch("DETACH DATABASE draft")?;
    }
    Ok(db)
}

pub struct Round {
    pub outcome: String,
    pub mode: String,
    pub unit: Option<String>,
    pub target_scaled: Option<i64>,
    pub position_scaled: i64,
}

pub fn read_round(db: &Connection, round_id: i64) -> Result<Round> {
    Ok(db.query_row("SELECT outcome,progress_mode,unit_label,target_scaled,
        COALESCE((SELECT position_scaled FROM events WHERE round_id=?1 AND kind='progress' ORDER BY event_order DESC LIMIT 1),0)
        FROM rounds WHERE round_id=?1", [round_id], |row| Ok(Round {
            outcome: row.get(0)?, mode: row.get(1)?, unit: row.get(2)?, target_scaled: row.get(3)?, position_scaled: row.get(4)?,
        }))?)
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProgressChoice<'a> {
    Disable,
    Continue,
    Restart(&'a str),
}

pub fn change_progress(db: &mut Connection, round_id: i64, choice: ProgressChoice) -> Result<i64> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if let ProgressChoice::Restart(event_id) = choice {
        if let Some(existing) = tx.query_row("SELECT round_id FROM events WHERE kind='restart' AND event_id=?1 AND replaced_round_id=?2", params![event_id,round_id], |row| row.get(0)).optional()? {
            return Ok(existing);
        }
    }
    let round = read_round(&tx, round_id)?;
    let (work_id, archived): (i64,bool) = tx.query_row("SELECT work_id, archived_at_ms IS NOT NULL FROM works JOIN rounds USING(work_id) WHERE round_id=?1", [round_id], |row| Ok((row.get(0)?,row.get(1)?)))?;
    let paused: bool = tx.query_row("SELECT COALESCE((SELECT kind='archive' FROM events WHERE round_id=?1 AND kind IN ('start','restart','archive','resume') ORDER BY event_order DESC LIMIT 1),0)", [round_id], |row| row.get(0))?;
    if archived || paused || round.outcome != "open" || round.position_scaled == 0 {
        return Err("操作需要一轮有进度的进行中记录".into());
    }
    let mode = if round.target_scaled.is_some() { "fixed" } else { "ongoing" };
    let result = match choice {
        ProgressChoice::Disable => {
            tx.execute("UPDATE rounds SET progress_mode='off' WHERE round_id=?1", [round_id])?;
            round_id
        }
        ProgressChoice::Continue => {
            tx.execute("UPDATE rounds SET progress_mode=?2 WHERE round_id=?1", params![round_id,mode])?;
            round_id
        }
        ProgressChoice::Restart(event_id) => {
            if round.mode != "off" { return Err("请先关闭本轮进度".into()); }
            restart_in(&tx, work_id, round_id, mode, event_id)?
        }
    };
    tx.commit()?;
    Ok(result)
}

fn restart_in(tx: &rusqlite::Transaction, work_id:i64, round_id:i64, mode:&str, event_id:&str) -> Result<i64> {
    tx.execute("UPDATE rounds SET outcome='stopped' WHERE round_id=?1", [round_id])?;
    let next_id: i64 = tx.query_row("INSERT INTO rounds(work_id,round_order,outcome,progress_mode,unit_label,target_scaled)
                SELECT work_id,round_order+1,'open',?2,unit_label,target_scaled FROM rounds WHERE round_id=?1 RETURNING round_id", params![round_id,mode], |row| row.get(0))?;
    tx.execute("INSERT INTO events(event_id,work_id,round_id,replaced_round_id,event_order,kind,time_precision,occurred_at_ms,submitted_at_ms)
                SELECT ?1,?2,?3,?4,(SELECT COALESCE(MAX(event_order),0)+1 FROM events WHERE work_id=?2),'restart','instant',time_ms,time_ms
                FROM (SELECT CAST(unixepoch('subsec')*1000 AS INTEGER) AS time_ms)",
                params![event_id,work_id,next_id,round_id])?;
    Ok(next_id)
}
