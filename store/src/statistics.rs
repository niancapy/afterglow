use crate::Result;
use jiff::{Timestamp, civil::Date, tz::TimeZone};
use rusqlite::{Connection, params};
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Default, Serialize)]
pub struct Summary {
    pub wanted: i64,
    pub active: i64,
    pub completed: i64,
    pub completed_works: i64,
    pub completed_rounds: i64,
}

#[derive(Serialize)]
pub struct Activity {
    pub work_id: i64,
    pub title: String,
    pub action: String,
    pub note: Option<String>,
}

#[derive(Serialize)]
pub struct Statistics {
    pub summary: BTreeMap<String, Summary>,
    pub days: BTreeMap<String, Vec<Activity>>,
}

pub fn read_statistics(db: &mut Connection, year: i16, category: Option<&str>, zone: &str) -> Result<Statistics> {
    if !(1..=9998).contains(&year) { return Err("年份超出范围".into()); }
    if !matches!(category, None | Some("book" | "screen" | "game")) { return Err("无效类别".into()); }
    if !matches!(zone, "Asia/Shanghai" | "UTC" | "Asia/Tokyo") { return Err("无效时区".into()); }
    let zone = TimeZone::get(zone)?;
    let start = Date::new(year, 1, 1)?;
    let end = Date::new(year + 1, 1, 1)?;
    let epoch = |date: Date| date.at(0, 0, 0, 0).to_zoned(zone.clone()).map(|time| time.timestamp().as_millisecond());
    let tx = db.transaction()?;
    let mut summary: BTreeMap<_, _> = ["book", "screen", "game"].into_iter().map(|key| (key.to_owned(), Summary::default())).collect();
    {
        let mut query = tx.prepare("SELECT w.category,
            SUM(w.archived_at_ms IS NULL AND r.round_id IS NULL),
            SUM(w.archived_at_ms IS NULL AND r.outcome IS 'open'),
            SUM(EXISTS(SELECT 1 FROM rounds WHERE work_id=w.work_id AND outcome='completed')),
            SUM((SELECT COUNT(*) FROM rounds WHERE work_id=w.work_id AND outcome='completed'))
            FROM works w LEFT JOIN rounds r ON r.round_id=(SELECT round_id FROM rounds WHERE work_id=w.work_id ORDER BY round_order DESC LIMIT 1)
            GROUP BY w.category")?;
        let mut rows = query.query([])?;
        while let Some(row) = rows.next()? {
            let completed = row.get(3)?;
            summary.insert(row.get(0)?, Summary { wanted: row.get(1)?, active: row.get(2)?, completed, completed_rounds: row.get(4)?, completed_works: completed });
        }
    }
    let mut days: BTreeMap<String, Vec<Activity>> = BTreeMap::new();
    {
        let mut query = tx.prepare("SELECT e.occurred_on,e.occurred_at_ms,w.work_id,w.title,
            CASE e.kind WHEN 'start' THEN '开始' WHEN 'restart' THEN '重开' WHEN 'resume' THEN '继续'
            WHEN 'finish' THEN '完成' WHEN 'note' THEN '感想' WHEN 'progress' THEN
                CASE WHEN e.completion_kind IS NULL THEN '推进' ELSE '推进并完成' END END,e.note_text,
            g.cleared,g.all_achievements,g.unlocked,g.total
            FROM events e JOIN works w ON e.work_id=w.work_id LEFT JOIN game_events g ON g.request_id=e.event_id WHERE (?1 IS NULL OR w.category=?1)
            AND e.kind IN ('start','restart','resume','progress','finish','note','game')
            AND ((e.occurred_on>=?2 AND e.occurred_on<?3) OR (e.occurred_at_ms>=?4 AND e.occurred_at_ms<?5))
            ORDER BY e.occurred_at_ms,w.work_id,e.event_order")?;
        let mut rows = query.query(params![category, start.to_string(), end.to_string(), epoch(start)?, epoch(end)?])?;
        while let Some(row) = rows.next()? {
            let day = match row.get::<_, Option<String>>(0)? {
                Some(date) => date,
                None => zone.to_datetime(Timestamp::from_millisecond(row.get(1)?)?).date().to_string(),
            };
            let action = match row.get::<_, Option<String>>(4)? {
                Some(action) => action,
                None => crate::game::description(row.get(6)?,row.get(7)?,row.get(8)?,row.get(9)?),
            };
            days.entry(day).or_default().push(Activity { work_id: row.get(2)?, title: row.get(3)?, action, note: row.get(5)? });
        }
    }
    tx.commit()?;
    Ok(Statistics { summary, days })
}
