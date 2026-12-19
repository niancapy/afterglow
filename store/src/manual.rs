use crate::Result;
use jiff::{Timestamp, civil::Date, tz::TimeZone};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};

#[derive(Clone, Copy, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventTime<'a> {
    Instant(i64),
    Date(&'a str),
    Unknown,
}

impl EventTime<'_> {
    fn shanghai_date(self) -> Result<Option<Date>> {
        match self {
            Self::Instant(ms) => Ok(Some(TimeZone::get("Asia/Shanghai")?
                .to_datetime(Timestamp::from_millisecond(ms)?).date())),
            Self::Date(text) => {
                let date: Date = text.parse()?;
                if date.to_string() != text || text.len() != 10 {
                    return Err("日期需要使用 YYYY-MM-DD".into());
                }
                Ok(Some(date))
            }
            Self::Unknown => Ok(None),
        }
    }
}

#[derive(Clone, Copy, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ManualState<'a> {
    Wanted,
    Active { #[serde(borrow)] start: EventTime<'a> },
    Completed { #[serde(borrow)] start: EventTime<'a>, #[serde(borrow)] finish: EventTime<'a> },
}

pub fn collect_manual_wanted(
    db: &mut Connection,
    request_id: &str,
    category: &str,
    title: &str,
) -> Result<i64> {
    collect_manual(db, request_id, category, title, ManualState::Wanted)
}

pub fn collect_manual(
    db: &mut Connection,
    request_id: &str,
    category: &str,
    title: &str,
    state: ManualState<'_>,
) -> Result<i64> {
    let title = title.trim();
    if request_id.trim().is_empty() || title.is_empty() {
        return Err("手录需要创建标识和标题".into());
    }
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let inserted = tx.execute(
        "INSERT INTO works(category,title,creation_request_id,created_at_ms)
         VALUES(?1,?2,?3,CAST(unixepoch('subsec')*1000 AS INTEGER))
         ON CONFLICT(creation_request_id) DO NOTHING",
        params![category, title, request_id],
    )?;
    let (work_id, submitted_at): (i64, i64) = tx.query_row(
        "SELECT work_id,created_at_ms FROM works WHERE creation_request_id=?1 AND category=?2",
        params![request_id, category],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    if inserted != 0 {
        initialize_round(&tx, work_id, submitted_at, "manual", request_id, state)?;
    }
    tx.commit()?;
    Ok(work_id)
}

pub(crate) fn initialize_round(tx: &rusqlite::Transaction<'_>, work_id: i64, submitted_at: i64, origin: &str, request_id: &str, state: ManualState<'_>) -> Result<()> {
        let (start, finish) = match state {
            ManualState::Wanted => return Ok(()),
            ManualState::Active { start } => (start, None),
            ManualState::Completed { start, finish } => (start, Some(finish)),
        };
        let start_date = start.shanghai_date()?;
        if let Some(end) = finish {
            let end_date = end.shanghai_date()?;
            let reversed = match (start, end) {
                (EventTime::Instant(first), EventTime::Instant(last)) => first > last,
                _ => start_date.zip(end_date).is_some_and(|(first, last)| first > last),
            };
            if reversed { return Err("完成时间早于开始时间".into()); }
        }
        let outcome = if finish.is_some() { "completed" } else { "open" };
        let round_id: i64 = tx.query_row("INSERT INTO rounds(work_id,round_order,outcome,progress_mode)
            VALUES(?1,1,?2,'off') RETURNING round_id", params![work_id, outcome], |row| row.get(0))?;
        for (kind, order, time) in [("start", 1, Some(start)), ("finish", 2, finish)] {
            let (precision, instant, date) = match time {
                Some(EventTime::Instant(ms)) => ("instant", Some(ms), None),
                Some(EventTime::Date(day)) => ("date", None, Some(day)),
                Some(EventTime::Unknown) => ("unknown", None, None),
                None => continue,
            };
            tx.execute("INSERT INTO events(event_id,work_id,round_id,event_order,kind,time_precision,occurred_at_ms,occurred_on,submitted_at_ms,completion_kind)
                VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,CASE WHEN ?5='finish' THEN 'manual' END)",
                params![format!("{origin}-{kind}:{request_id}"), work_id, round_id, order, kind, precision, instant, date, submitted_at])?;
        }
    Ok(())
}

pub fn add_note(
    db: &mut Connection,
    work_id: i64,
    event_id: &str,
    text: &str,
) -> Result<Option<i64>> {
    let text = text.trim();
    if event_id.trim().is_empty() || text.is_empty() {
        return Err("感想需要事件标识和正文".into());
    }
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let existing = tx.query_row(
        "SELECT round_id FROM events WHERE event_id=?1 AND work_id=?2 AND kind='note' AND note_text=?3",
        params![event_id, work_id, text], |row| row.get(0),
    ).optional()?;
    if let Some(round_id) = existing {
        return Ok(round_id);
    }
    let round_id = tx.query_row(
        "INSERT INTO events(event_id,work_id,round_id,event_order,kind,time_precision,occurred_at_ms,submitted_at_ms,note_text)
         SELECT ?1,?2,(SELECT round_id FROM rounds WHERE work_id=?2 ORDER BY round_order DESC LIMIT 1),
                (SELECT COALESCE(MAX(event_order),0)+1 FROM events WHERE work_id=?2),'note','instant',time_ms,time_ms,?3
         FROM (SELECT CAST(unixepoch('subsec')*1000 AS INTEGER) AS time_ms) RETURNING round_id",
        params![event_id, work_id, text], |row| row.get(0),
    )?;
    tx.commit()?;
    Ok(round_id)
}
