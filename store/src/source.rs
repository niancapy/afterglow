use crate::{ManualState, Result, manual::initialize_round};
use rusqlite::{Connection, TransactionBehavior, params};

pub struct SourceWork<'a> {
    pub source_id: &'a str,
    pub source_name: &'a str,
    pub category: &'a str,
    pub external_id: &'a str,
    pub title: &'a str,
    pub snapshot: &'a str,
}

pub fn collect_source(db: &mut Connection, work: &SourceWork<'_>, cover: Option<(&str, &[u8])>, state: ManualState<'_>) -> Result<i64> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let inserted = tx.execute("INSERT INTO works(category,title,created_at_ms,source_id,external_id,source_name,source_snapshot_json,snapshot_at_ms)
        VALUES(?1,?2,CAST(unixepoch('subsec')*1000 AS INTEGER),?3,?4,?5,?6,CAST(unixepoch('subsec')*1000 AS INTEGER))
        ON CONFLICT(source_id,category,external_id) DO NOTHING", params![work.category, work.title, work.source_id, work.external_id, work.source_name, work.snapshot])?;
    let (id, created): (i64, i64) = tx.query_row("SELECT work_id,created_at_ms FROM works WHERE source_id=?1 AND category=?2 AND external_id=?3", params![work.source_id,work.category,work.external_id], |row| Ok((row.get(0)?,row.get(1)?)))?;
    if inserted != 0 {
        if let Some((mime, bytes)) = cover {
            tx.execute("INSERT INTO assets(work_id,asset_key,role,media_type,content) VALUES(?1,'cover','cover',?2,?3)", params![id,mime,bytes])?;
        }
        let request_id: String = tx.query_row("SELECT lower(hex(randomblob(16)))", [], |row| row.get(0))?;
        initialize_round(&tx, id, created, work.source_id, &request_id, state)?;
    }
    tx.commit()?;
    Ok(id)
}

pub fn refresh_source(db: &mut Connection, work_id: i64, work: &SourceWork<'_>, cover: Option<(&str, &[u8])>) -> Result<()> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let changed = tx.execute(
        "UPDATE works SET title=?5, source_name=?6, snapshot_at_ms=CAST(unixepoch('subsec')*1000 AS INTEGER),
         source_snapshot_json=json_set(?7,'$.has_cover',json(CASE WHEN ?8 OR EXISTS(
             SELECT 1 FROM assets WHERE work_id=?1 AND asset_key='cover') THEN 'true' ELSE 'false' END))
         WHERE work_id=?1 AND source_id=?2 AND category=?3 AND external_id=?4",
        params![work_id, work.source_id, work.category, work.external_id, work.title, work.source_name, work.snapshot, cover.is_some()],
    )?;
    if changed != 1 { return Err("收藏与刷新资料的来源身份不一致".into()); }
    if let Some((mime, bytes)) = cover {
        tx.execute("INSERT INTO assets(work_id,asset_key,role,media_type,content) VALUES(?1,'cover','cover',?2,?3)
            ON CONFLICT(work_id,asset_key) DO UPDATE SET media_type=excluded.media_type,content=excluded.content,source_url=NULL",
            params![work_id, mime, bytes])?;
    }
    tx.commit()?;
    Ok(())
}
