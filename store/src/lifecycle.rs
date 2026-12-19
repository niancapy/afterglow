use crate::{progress::start_in, read_round, restart_in, Result};
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};

#[derive(serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action<'a> {
    Archive,
    Restore,
    StartArchived,
    Resume,
    Restart { position: &'a str, target: Option<&'a str> },
    Finish { position: &'a str, target: Option<&'a str> },
}

pub fn act(db: &mut Connection, work: i64, previous: Option<i64>, event: &str, action: Action) -> Result<()> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let old = tx.query_row("SELECT work_id,round_id,replaced_round_id,kind,completion_kind FROM events WHERE event_id=?1", [event], |row|
        Ok((row.get::<_,i64>(0)?,row.get::<_,Option<i64>>(1)?,row.get::<_,Option<i64>>(2)?,row.get::<_,String>(3)?,row.get::<_,Option<String>>(4)?))).optional()?;
    if let Some((owner, round, replaced, kind, completion)) = old {
        let matches = match action {
            Action::Archive => kind == "archive" && round == previous,
            Action::Restore => kind == "restore" && round == previous,
            Action::Resume => kind == "resume" && round == previous,
            Action::Restart {..} => kind == "restart" && replaced == previous,
            Action::StartArchived => kind == "start" && previous == tx.query_row("SELECT prior.round_id FROM rounds started LEFT JOIN rounds prior ON prior.work_id=started.work_id AND prior.round_order=started.round_order-1 WHERE started.round_id=?1", [round], |row| row.get(0))?,
            Action::Finish {..} => round == previous && matches!(completion.as_deref(),Some("manual" | "filled")),
        };
        return if owner == work && matches {Ok(())} else {Err("动作标识已被使用".into())};
    }
    let (archived, current): (bool, Option<i64>) = tx.query_row("SELECT archived_at_ms IS NOT NULL,
        (SELECT round_id FROM rounds WHERE work_id=?1 ORDER BY round_order DESC LIMIT 1) FROM works WHERE work_id=?1", [work], |row| Ok((row.get(0)?,row.get(1)?)))?;
    if current != previous { return Err("轮次已改变，请重新打开条目".into()); }
    let now:i64 = tx.query_row("SELECT CAST(unixepoch('subsec')*1000 AS INTEGER)", [], |row| row.get(0))?;
    let append = |kind:&str, position:Option<i64>, completion:Option<&str>| -> Result<()> {
        tx.execute("INSERT INTO events(event_id,work_id,round_id,event_order,kind,time_precision,occurred_at_ms,submitted_at_ms,position_scaled,completion_kind)
            SELECT ?1,?2,?3,COALESCE(MAX(event_order),0)+1,?4,'instant',?5,?5,?6,?7 FROM events WHERE work_id=?2",
            params![event,work,current,kind,now,position,completion])?;
        Ok(())
    };
    let restore = || tx.execute("UPDATE works SET archived_at_ms=NULL WHERE work_id=?1", [work]);
    match action {
        Action::Archive if !archived => {
            if let Some(id) = current {
                if read_round(&tx,id)?.outcome != "open" { return Err("已结束的轮次不能归档".into()); }
            }
            tx.execute("UPDATE works SET archived_at_ms=?2 WHERE work_id=?1",params![work,now])?;
            append("archive",None,None)?;
        }
        Action::Restore if archived => { restore()?; append("restore",None,None)?; }
        Action::StartArchived if archived => { restore()?; start_in(&tx,work,current,event)?; }
        Action::Resume | Action::Restart {..} | Action::Finish {..} => {
            let id = current.ok_or("没有进行中的轮次")?;
            let round = read_round(&tx,id)?;
            if round.outcome != "open" { return Err("本轮已经结束".into()); }
            let paused:bool = tx.query_row("SELECT kind='archive' FROM events WHERE round_id=?1 AND kind IN ('start','restart','resume','archive') ORDER BY event_order DESC LIMIT 1",[id],|row|row.get(0))?;
            let future:bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM events WHERE round_id=?1 AND kind IN ('start','restart','resume','progress','game') AND (occurred_at_ms>?2 OR occurred_on>date(?2/1000,'unixepoch','+8 hours')))",params![id,now],|row|row.get(0))?;
            if future { return Err("操作时间早于本轮已有记录".into()); }
            if let Action::Restart {position,target} | Action::Finish {position,target} = action {
                if position != round.position_scaled.to_string() || target != round.target_scaled.map(|value|value.to_string()).as_deref() {
                    return Err("进度已改变，请重新打开条目核对".into());
                }
            }
            match action {
                Action::Resume if archived || paused => { restore()?; append("resume",None,None)?; }
                Action::Restart {..} if archived || paused => {
                    restore()?;
                    restart_in(&tx,work,id,&round.mode,event)?;
                }
                Action::Finish {..} if !archived && !paused => {
                    if let Some(goal) = round.target_scaled.filter(|goal| *goal > round.position_scaled) {
                        append("progress",Some(goal),Some("filled"))?;
                    } else { append("finish",None,Some("manual"))?; }
                    tx.execute("UPDATE rounds SET outcome='completed',target_scaled=COALESCE(target_scaled,NULLIF(?2,0)) WHERE round_id=?1",params![id,round.position_scaled])?;
                }
                _ => return Err("本轮状态已改变，请重新打开条目".into()),
            }
        }
        _ => return Err("归档状态已改变，请重新打开条目".into()),
    }
    tx.commit()?;
    Ok(())
}
