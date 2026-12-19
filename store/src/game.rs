use crate::{progress::{active_category, scaled}, Result};
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default, Serialize)]
pub struct GameRound {
    pub enabled: bool,
    pub unlocked: i64,
    pub total: Option<i64>,
    pub cleared: bool,
    pub perfected: bool,
}

#[derive(Serialize)]
pub struct GameRecord {
    pub hours_scaled: Option<String>,
    pub needs_initial_hours: bool,
    pub platforms: Vec<String>,
    pub rounds: BTreeMap<i64, GameRound>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct GameChange {
    pub add_hours: Option<String>,
    pub initial_hours: Option<String>,
    pub platforms: Option<Vec<String>>,
    pub round: Option<RoundChange>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RoundChange {
    pub round_id: i64,
    pub enabled: bool,
    pub unlocked: i64,
    pub total: Option<i64>,
    pub cleared: bool,
    pub perfected: bool,
    #[serde(default)]
    pub confirm_fill: bool,
}

pub(crate) fn validate_platforms(platforms: &[String]) -> Result<()> {
    let mut unique = BTreeSet::new();
    for platform in platforms {
        if platform.is_empty() || platform.trim() != platform || !unique.insert(platform) {
            return Err("游玩平台名称为空、含首尾空白或重复".into());
        }
    }
    Ok(())
}

pub fn read(db: &Connection, work_id: i64) -> Result<GameRecord> {
    let (hours, platforms, legacy): (Option<i64>, String, bool) = db.query_row(
        "SELECT total_tenths, COALESCE(platforms_json,'[]'), EXISTS(SELECT 1 FROM rounds r JOIN events e USING(work_id,round_id)
         WHERE r.work_id=?1 AND r.unit_label IN ('小时','分钟','秒') AND e.kind='progress')
         FROM works LEFT JOIN game_works USING(work_id) WHERE work_id=?1 AND category='game'", [work_id],
         |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?))).optional()?.ok_or("此收藏不是游戏")?;
    let mut query = db.prepare("SELECT r.round_id, COALESCE(g.enabled,0), COALESCE(g.unlocked,0),g.total,
        EXISTS(SELECT 1 FROM game_events WHERE round_id=r.round_id AND cleared),
        EXISTS(SELECT 1 FROM game_events WHERE round_id=r.round_id AND all_achievements)
        FROM rounds r LEFT JOIN game_rounds g USING(work_id,round_id) WHERE r.work_id=?1")?;
    let rounds = query.query_map([work_id], |row| Ok((row.get(0)?, GameRound { enabled: row.get(1)?, unlocked: row.get(2)?,
        total: row.get(3)?, cleared: row.get(4)?, perfected: row.get(5)? })))?.collect::<rusqlite::Result<_>>()?;
    Ok(GameRecord {hours_scaled: hours.map(|value| value.to_string()), needs_initial_hours: hours.is_none() && legacy,
        platforms: serde_json::from_str(&platforms)?, rounds})
}

pub fn save(db: &mut Connection, work_id: i64, event_id: &str, change: GameChange) -> Result<()> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let record = read(&tx, work_id)?;
    let payload = serde_json::to_value(&change)?;
    let previous: Option<String> = tx.query_row("SELECT payload_json FROM game_requests WHERE work_id=?1 AND request_id=?2",
        params![work_id,event_id], |row| row.get(0)).optional()?;
    if let Some(previous) = previous {
        return if payload == serde_json::from_str::<serde_json::Value>(&previous)? { Ok(()) } else { Err("动作标识已被使用".into()) };
    }
    if change.add_hours.is_none() && change.initial_hours.is_none() && change.platforms.is_none() && change.round.is_none() {
        return Err("请选择要保存的游玩记录".into());
    }
    tx.execute("INSERT INTO game_requests(work_id,request_id,payload_json) VALUES (?1,?2,?3)", params![work_id,event_id,payload.to_string()])?;
    if change.add_hours.is_some() || change.initial_hours.is_some() || change.platforms.is_some() {
        let mut hours = record.hours_scaled.as_deref().map(str::parse::<i64>).transpose()?;
        if let Some(initial) = change.initial_hours.as_deref() {
            if !record.needs_initial_hours { return Err("只有尚未设置旧时长的收藏可以设置起点".into()); }
            hours = Some(if matches!(initial,"0"|"0.0") {0} else {scaled(initial,"game","小时")?});
        }
        if let Some(add) = change.add_hours.as_deref() {
            if hours.is_none() && record.needs_initial_hours { return Err("请先设置已有累计时长".into()); }
            hours = Some(hours.unwrap_or(0).checked_add(scaled(add,"game","小时")?).ok_or("累计时长超出范围")?);
        }
        let platforms = change.platforms.as_ref().unwrap_or(&record.platforms);
        validate_platforms(platforms)?;
        tx.execute("INSERT INTO game_works(work_id,total_tenths,platforms_json) VALUES (?1,?2,?3)
            ON CONFLICT(work_id) DO UPDATE SET total_tenths=excluded.total_tenths,platforms_json=excluded.platforms_json",
            params![work_id,hours,serde_json::to_string(platforms)?])?;
    }
    if let Some(round) = change.round {
        let old = record.rounds.get(&round.round_id).ok_or("轮次不属于此收藏")?;
        active_category(&tx, round.round_id)?;
        save_round(&tx, work_id, event_id, round, old)?;
    }
    tx.commit()?;
    Ok(())
}

fn save_round(db: &Connection, work_id: i64, event_id: &str, round: RoundChange, old: &GameRound) -> Result<()> {
    const MAX_SAFE: i64 = 9_007_199_254_740_991;
    if (old.cleared && !round.cleared) || (old.perfected && !round.perfected) { return Err("已保存的达成日期不能撤销".into()); }
    let (mut unlocked,total) = if round.enabled { (round.unlocked,round.total) } else { (old.unlocked,old.total) };
    if !(0..=MAX_SAFE).contains(&unlocked) || total.is_some_and(|limit| !(1..=MAX_SAFE).contains(&limit) || unlocked>limit) {
        return Err("请核对成就数量及总数".into());
    }
    if round.perfected && let Some(limit) = total && unlocked < limit {
        if !round.confirm_fill { return Err("请确认补足已解锁成就".into()); }
        unlocked = limit;
    }
    let cleared = round.cleared && !old.cleared;
    let perfected = !old.perfected && (round.perfected || (round.enabled && total==Some(unlocked)));
    let counts_changed = unlocked!=old.unlocked || total!=old.total;
    db.execute("INSERT INTO game_rounds(work_id,round_id,enabled,unlocked,total) VALUES (?1,?2,?3,?4,?5)
        ON CONFLICT(round_id) DO UPDATE SET enabled=excluded.enabled,unlocked=excluded.unlocked,total=excluded.total",
        params![work_id,round.round_id,round.enabled,unlocked,total])?;
    if cleared || perfected || counts_changed {
        let inserted = db.execute("INSERT INTO events(event_id,work_id,round_id,event_order,kind,time_precision,occurred_at_ms,submitted_at_ms)
            SELECT ?1,?2,?3,(SELECT COALESCE(MAX(event_order),0)+1 FROM events WHERE work_id=?2),'game','instant',now_ms,now_ms
            FROM (SELECT CAST(unixepoch('subsec')*1000 AS INTEGER) AS now_ms) WHERE NOT EXISTS(SELECT 1 FROM events WHERE round_id=?3
            AND kind IN ('start','restart','resume','progress','game') AND (occurred_at_ms>now_ms OR occurred_on>date(now_ms/1000,'unixepoch','+8 hours')))",
            params![event_id,work_id,round.round_id])?;
        if inserted != 1 { return Err("游玩记录时间早于本轮已有记录".into()); }
        db.execute("INSERT INTO game_events(work_id,round_id,request_id,cleared,all_achievements,unlocked,total) VALUES (?1,?2,?3,?4,?5,?6,?7)",
            params![work_id,round.round_id,event_id,cleared,perfected,counts_changed.then_some(unlocked),if counts_changed {total} else {None}])?;
    }
    Ok(())
}

pub fn description(cleared: bool, perfected: bool, unlocked: Option<i64>, total: Option<i64>) -> String {
    let mut parts = Vec::new();
    if cleared { parts.push("已通关".to_owned()); }
    if perfected { parts.push("全成就".to_owned()); }
    if let Some(count) = unlocked {
        parts.push(match total { Some(total) => format!("成就 {count} / {total}"), None => format!("已解锁 {count} 个成就") });
    }
    parts.join(" · ")
}
