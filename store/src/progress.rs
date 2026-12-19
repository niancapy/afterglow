use crate::{read_round, Result};
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};

pub fn start_round(db: &mut Connection, work: i64, previous: Option<i64>, event: &str) -> Result<i64> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let round = start_in(&tx, work, previous, event)?;
    tx.commit()?;
    Ok(round)
}

pub(crate) fn start_in(tx: &rusqlite::Transaction, work: i64, previous: Option<i64>, event: &str) -> Result<i64> {
    if let Some(id) = tx.query_row("SELECT round_id FROM events WHERE work_id=?1 AND event_id=?2 AND kind='start'", params![work,event], |row| row.get(0)).optional()? {
        return Ok(id);
    }
    let round: i64 = tx.query_row("INSERT INTO rounds(work_id,round_order,outcome,progress_mode)
        SELECT w.work_id,COALESCE(r.round_order,0)+1,'open','off' FROM works w LEFT JOIN rounds r
        ON r.round_id=(SELECT round_id FROM rounds WHERE work_id=w.work_id ORDER BY round_order DESC LIMIT 1)
        WHERE w.work_id=?1 AND (w.archived_at_ms IS NULL OR r.outcome='completed') AND r.round_id IS ?2 AND r.outcome IS NOT 'open' RETURNING round_id",
        params![work,previous], |row| row.get(0)).optional()?.ok_or("收藏状态已改变，请刷新后再开始")?;
    tx.execute("UPDATE works SET archived_at_ms=NULL WHERE work_id=?1 AND archived_at_ms IS NOT NULL", [work])?;
    tx.execute("INSERT INTO events(event_id,work_id,round_id,event_order,kind,time_precision,occurred_at_ms,submitted_at_ms)
        SELECT ?1,?2,?3,COALESCE(MAX(event_order),0)+1,'start','instant',CAST(unixepoch('subsec')*1000 AS INTEGER),CAST(unixepoch('subsec')*1000 AS INTEGER) FROM events WHERE work_id=?2",
        params![event,work,round])?;
    Ok(round)
}

pub(crate) fn active_category(db: &Connection, round: i64) -> Result<String> {
    db.query_row("SELECT category FROM works JOIN rounds USING(work_id) WHERE round_id=?1 AND outcome='open'
        AND archived_at_ms IS NULL AND (SELECT kind FROM events WHERE round_id=?1 AND kind IN ('start','restart','archive','resume') ORDER BY event_order DESC LIMIT 1) <> 'archive'",
        [round], |row| row.get(0)).optional()?.ok_or_else(|| "操作需要进行中的轮次".into())
}

pub(crate) fn scaled(value: &str, category: &str, unit: &str) -> Result<i64> {
    let (whole, fraction) = value.split_once('.').unwrap_or((value, "0"));
    if whole.is_empty() || !whole.bytes().all(|digit| digit.is_ascii_digit()) || fraction.len() != 1 || !fraction.as_bytes()[0].is_ascii_digit() {
        return Err("请填写正数，最多保留一位小数".into());
    }
    let tenth = i64::from(fraction.as_bytes()[0] - b'0');
    if tenth != 0 && !(category == "game" && matches!(unit, "小时" | "分钟" | "秒")) {
        return Err("该单位只接受整数".into());
    }
    whole.parse::<i64>()?.checked_mul(10).and_then(|number| number.checked_add(tenth))
        .filter(|number| *number > 0).ok_or_else(|| "数值必须为正且在可保存范围内".into())
}

pub fn set_initial_goal(db: &mut Connection, round_id: i64, unit: &str, target: Option<&str>) -> Result<()> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let category = active_category(&tx, round_id)?;
    let unit = unit.trim();
    if unit.is_empty() { return Err("请填写进度单位".into()); }
    if read_round(&tx, round_id)?.position_scaled != 0 { return Err("本轮已经记录进度".into()); }
    let target = target.map(|value| scaled(value, &category, unit)).transpose()?;
    tx.execute("UPDATE rounds SET progress_mode=CASE WHEN ?3 IS NULL THEN 'ongoing' ELSE 'fixed' END,unit_label=?2,target_scaled=?3 WHERE round_id=?1",
        params![round_id,unit,target])?;
    tx.commit()?;
    Ok(())
}

pub fn record_progress(db: &mut Connection, round_id: i64, event: &str, position: &str) -> Result<()> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let round = read_round(&tx, round_id)?;
    let category: String = tx.query_row("SELECT category FROM works JOIN rounds USING(work_id) WHERE round_id=?1", [round_id], |row| row.get(0))?;
    let position = scaled(position, &category, round.unit.as_deref().ok_or("请先设置进度单位")?)?;
    let previous: Option<bool> = tx.query_row("SELECT kind='progress' AND round_id IS ?2 AND position_scaled IS ?3 FROM events WHERE event_id=?1",
        params![event,round_id,position], |row| row.get(0)).optional()?;
    if let Some(matches) = previous { return if matches { Ok(()) } else { Err("动作标识已被使用".into()) }; }
    if position == round.position_scaled { return Ok(()); }
    active_category(&tx, round_id)?;
    if round.mode == "off" { return Err("请先开启本轮进度".into()); }
    if position < round.position_scaled || round.target_scaled.is_some_and(|target| position > target) {
        return Err("累计位置不能倒退或超过目标".into());
    }
    let reached = round.target_scaled == Some(position);
    let inserted = tx.execute("INSERT INTO events(event_id,work_id,round_id,event_order,kind,time_precision,occurred_at_ms,submitted_at_ms,position_scaled,completion_kind)
        SELECT ?1,r.work_id,?2,(SELECT COALESCE(MAX(event_order),0)+1 FROM events WHERE work_id=r.work_id),'progress','instant',now_ms,now_ms,?3,CASE WHEN ?4 THEN 'reached' END
        FROM rounds r CROSS JOIN (SELECT CAST(unixepoch('subsec')*1000 AS INTEGER) AS now_ms) WHERE round_id=?2
        AND NOT EXISTS(SELECT 1 FROM events WHERE round_id=?2 AND kind IN ('start','restart','resume','progress','game') AND
        (occurred_at_ms>now_ms OR occurred_on>date(now_ms/1000,'unixepoch','+8 hours')))", params![event,round_id,position,reached])?;
    if inserted == 0 { return Err("推进时间早于本轮已有记录".into()); }
    if reached { tx.execute("UPDATE rounds SET outcome='completed' WHERE round_id=?1", [round_id])?; }
    tx.commit()?;
    Ok(())
}
