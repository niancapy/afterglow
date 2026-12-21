use super::{blob_path, digest, publish_asset};
use crate::Result;
use rusqlite::{Connection, params, params_from_iter, types::{Value as SqlValue, ValueRef}};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::{BTreeMap, BTreeSet}, fs, path::Path};

type Record = BTreeMap<String, Value>;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Document {
    format_version: u32,
    work: Record,
    rounds: Vec<Record>,
    events: Vec<Record>,
    assets: Vec<Asset>,
    #[serde(skip_serializing_if = "Option::is_none")]
    game: Option<Game>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Game {
    work: Option<Record>,
    rounds: Vec<Record>,
    requests: Vec<Record>,
    events: Vec<Record>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Asset {
    asset_key: String,
    role: String,
    media_type: String,
    source_url: Option<String>,
    file: String,
}

fn extension(media_type: &str) -> &str {
    match media_type {
        "image/jpeg" => "jpg",
        "image/png" => "png",
        "image/webp" => "webp",
        "image/gif" => "gif",
        _ => "bin",
    }
}

fn asset_name(media_type: &str, bytes: &[u8]) -> String {
    format!("{}.{}", digest(bytes), extension(media_type))
}

pub(super) fn asset_names(db: &Connection, id: Option<i64>) -> Result<BTreeSet<String>> {
    let mut query = db.prepare("SELECT media_type,content FROM assets WHERE ?1 IS NULL OR work_id=?1")?;
    let mut rows = query.query([id])?;
    let mut names = BTreeSet::new();
    while let Some(row) = rows.next()? {
        names.insert(asset_name(row.get_ref(0)?.as_str()?, row.get_ref(1)?.as_blob()?));
    }
    Ok(names)
}

fn records(db: &Connection, table: &str, order: &str, id: i64) -> Result<Vec<Record>> {
    let mut query = db.prepare(&format!("SELECT * FROM {table} WHERE work_id=?1 ORDER BY {order}"))?;
    let names: Vec<_> = query.column_names().map(str::to_owned).collect();
    let mut rows = query.query([id])?;
    let mut result = Vec::new();
    while let Some(row) = rows.next()? {
        let mut record = Record::new();
        for (index, name) in names.iter().enumerate() {
            if name == "work_id" && table != "works" { continue; }
            let value = match row.get_ref(index)? {
                ValueRef::Null => Value::Null,
                ValueRef::Integer(number) => number.into(),
                ValueRef::Text(bytes) if name.ends_with("_json") => {
                    let mut object: Value = serde_json::from_slice(bytes)?;
                    object.sort_all_objects();
                    object
                }
                ValueRef::Text(bytes) => std::str::from_utf8(bytes)?.into(),
                _ => return Err(format!("{table}.{name} 数据类型不受支持").into()),
            };
            record.insert(name.clone(), value);
        }
        result.push(record);
    }
    Ok(result)
}

fn validate_source_snapshot(work: &Record) -> Result<()> {
    let Some(snapshot) = work.get("source_snapshot_json") else { return Ok(()) };
    // 旧快照可以缺少可选字段，已提供的值须能被书架和详情按原类型读取。
    for field in ["version_hint", "summary"] {
        if !matches!(snapshot[field], Value::Null | Value::String(_)) {
            return Err(format!("来源快照 {field} 应为文本").into());
        }
    }
    if !matches!(snapshot["has_cover"], Value::Null | Value::Bool(_)) {
        return Err("来源快照 has_cover 应为布尔值".into());
    }
    if !snapshot["facts"].is_null() {
        let facts = snapshot["facts"].as_array().ok_or("来源快照 facts 应为数组")?;
        for fact in facts {
            if fact["label"].as_str().is_none() || fact["value"].as_str().is_none() {
                return Err("来源快照 facts 每项的 label 和 value 应为文本".into());
            }
        }
    }
    Ok(())
}

pub(super) fn encode(db: &Connection, id: i64, root: &Path) -> Result<Vec<u8>> {
    encode_work(db, id, Some(root))
}

pub(super) fn encode_catalog(db: &Connection, id: i64) -> Result<Vec<u8>> {
    encode_work(db, id, None)
}

fn encode_work(db: &Connection, id: i64, root: Option<&Path>) -> Result<Vec<u8>> {
    validate_history(db, id)?;
    let work = records(db, "works", "work_id", id)?.pop().ok_or("作品不存在")?;
    validate_source_snapshot(&work)?;
    let mut query = db.prepare("SELECT asset_key,role,media_type,source_url,content FROM assets WHERE work_id=?1 ORDER BY asset_key")?;
    let mut rows = query.query([id])?;
    let mut assets = Vec::new();
    while let Some(row) = rows.next()? {
        let media_type: String = row.get(2)?;
        let bytes = row.get_ref(4)?.as_blob()?;
        let file = match root {
            Some(root) => {
                let name = asset_name(&media_type, bytes);
                publish_asset(root, &name, bytes)?;
                name
            }
            None => std::str::from_utf8(bytes)?.to_owned(),
        };
        assets.push(Asset {asset_key: row.get(0)?, role: row.get(1)?, media_type, source_url: row.get(3)?, file});
    }
    let game = if work["category"] == "game" {
        let data = Game { work: records(db,"game_works","work_id",id)?.pop(), rounds: records(db,"game_rounds","round_id",id)?,
            requests: records(db,"game_requests","request_id",id)?, events: records(db,"game_events","request_id",id)? };
        (data.work.is_some() || !data.rounds.is_empty() || !data.requests.is_empty() || !data.events.is_empty()).then_some(data)
    } else { None };
    let document = Document {format_version: if game.is_some() {2} else {1}, work, rounds: records(db, "rounds", "round_order", id)?, events: records(db, "events", "event_order", id)?, assets, game};
    let mut bytes = serde_json::to_vec_pretty(&document)?;
    bytes.push(b'\n');
    Ok(bytes)
}

fn insert_records(db: &Connection, table: &str, id: i64, rows: Vec<Record>) -> Result<()> {
    if rows.is_empty() { return Ok(()); }
    let columns = db.prepare_cached("SELECT name,type,\"notnull\" OR pk>0 FROM pragma_table_info(?1) ORDER BY cid")?
        .query_map([table], |row| Ok((row.get::<_,String>(0)?, row.get::<_,String>(1)?, row.get::<_,bool>(2)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let placeholders = vec!["?"; columns.len()].join(",");
    let mut insert = db.prepare_cached(&format!("INSERT INTO {table} VALUES ({placeholders})"))?;
    for mut record in rows {
        let mut values = Vec::with_capacity(columns.len());
        for (name, affinity, required) in &columns {
            if table != "works" && name == "work_id" {
                values.push(SqlValue::Integer(id));
                continue;
            }
            let value = record.remove(name).unwrap_or(Value::Null);
            values.push(match value {
                Value::Null if !required => SqlValue::Null,
                Value::Object(_) if name.ends_with("_json") => SqlValue::Text(serde_json::to_string(&value)?),
                Value::Array(_) if name == "platforms_json" => SqlValue::Text(serde_json::to_string(&value)?),
                Value::String(text) if affinity == "TEXT" && !name.ends_with("_json") => SqlValue::Text(text),
                Value::Number(number) if affinity == "INTEGER" => SqlValue::Integer(number.as_i64().ok_or_else(|| format!("{table}.{name} 需要 64 位整数"))?),
                _ => return Err(format!("{table}.{name} 缺失或类型错误").into()),
            });
        }
        if let Some(name) = record.keys().next() { return Err(format!("{table} 含不支持的字段 {name}").into()); }
        insert.execute(params_from_iter(values))?;
    }
    Ok(())
}

// 对绑定的整数加一元 +，避免 SQLite STAT4 在每部作品换参时重新编译校验语句。
fn validate_history(db: &Connection, id: i64) -> Result<()> {
    let mut platforms = db.prepare_cached("SELECT platforms_json FROM game_works WHERE work_id=+?1")?;
    for json in platforms.query_map([id], |row| row.get::<_,String>(0))? {
        crate::game::validate_platforms(&serde_json::from_str::<Vec<String>>(&json?)?)?;
    }
    let invalid_game: bool = db.prepare_cached("SELECT
        EXISTS (SELECT 1 FROM events e LEFT JOIN game_events g ON e.event_id=g.request_id
          WHERE e.work_id=+?1 AND ((e.kind='game') <> (g.request_id IS NOT NULL) OR e.round_id<>g.round_id OR e.work_id<>g.work_id)) OR
        EXISTS (SELECT 1 FROM game_events g JOIN game_requests r USING(request_id) WHERE g.work_id=+?1 AND r.work_id<>g.work_id)")?
        .query_row([id], |row| row.get(0))?;
    if invalid_game { return Err("游戏平台、游玩事件或请求与本轮不一致".into()); }
    let invalid_counts: bool = db.prepare_cached("WITH counted AS (
        SELECT g.round_id,g.unlocked,g.total,row_number() OVER (PARTITION BY g.round_id ORDER BY e.event_order DESC) AS newest
        FROM game_events g JOIN events e ON e.event_id=g.request_id WHERE g.work_id=+?1 AND g.unlocked IS NOT NULL)
        SELECT EXISTS(SELECT 1 FROM game_events g LEFT JOIN game_rounds r USING(work_id,round_id)
            WHERE g.work_id=+?1 AND r.round_id IS NULL) OR
        EXISTS(SELECT 1 FROM game_rounds r LEFT JOIN counted c ON c.round_id=r.round_id AND c.newest=1
            WHERE r.work_id=+?1 AND (r.unlocked<>COALESCE(c.unlocked,0) OR r.total IS NOT c.total OR
            (r.total IS NOT NULL AND (r.unlocked=r.total) <> EXISTS(
                SELECT 1 FROM game_events g WHERE g.round_id=r.round_id AND g.all_achievements))))")?
        .query_row([id], |row| row.get(0))?;
    if invalid_counts { return Err("本轮成就数量与游玩历史或全成就记录不一致".into()); }
    // 按轮次查事件时也限定作品，复用 (work_id, event_order) 索引。
    let invalid: bool = db.prepare_cached("SELECT EXISTS (SELECT 1 FROM rounds r JOIN works w USING(work_id) WHERE work_id=+?1 AND (
        r.round_id<=0 OR NOT EXISTS(SELECT 1 FROM events WHERE round_id=r.round_id AND kind IN ('start','restart')) OR
        (r.outcome='completed') <> EXISTS(SELECT 1 FROM events WHERE round_id=r.round_id AND completion_kind IS NOT NULL) OR
        (r.outcome='stopped') <> EXISTS(SELECT 1 FROM events WHERE replaced_round_id=r.round_id) OR
        (r.outcome='open' AND EXISTS(SELECT 1 FROM rounds later WHERE later.work_id=+?1 AND later.round_order>r.round_order)) OR
        (r.target_scaled%10<>0 AND NOT (w.category='game' AND r.unit_label IN ('小时','分钟','秒'))) OR
        EXISTS(SELECT 1 FROM events e JOIN rounds old ON old.round_id=e.replaced_round_id
            WHERE e.work_id=r.work_id AND e.round_id=r.round_id AND old.round_order>=r.round_order) OR
        EXISTS(SELECT 1 FROM events WHERE work_id=r.work_id AND round_id=r.round_id AND kind='finish' AND r.target_scaled IS NOT
            (SELECT max(position_scaled) FROM events WHERE work_id=r.work_id AND round_id=r.round_id)) OR
        EXISTS(SELECT 1 FROM events start JOIN events prior USING(round_id)
            WHERE prior.work_id=r.work_id AND start.round_id=r.round_id AND start.kind IN ('start','restart') AND prior.event_order<start.event_order) OR
        EXISTS(SELECT 1 FROM events finish JOIN events later USING(round_id)
            WHERE later.work_id=r.work_id AND finish.round_id=r.round_id AND finish.completion_kind IS NOT NULL
            AND later.kind IN ('progress','resume','game') AND later.event_order>finish.event_order
            AND (finish.completion_kind<>'retargeted' OR later.kind='progress' OR later.submitted_at_ms>finish.retargeted_at_ms))))")?
        .query_row([id], |row| row.get(0))?;
    if invalid { return Err("轮次与开始、重开、完成或目标记录不一致".into()); }
    let invalid: bool = db.prepare_cached("WITH ordered AS (
        SELECT r.target_scaled,r.unit_label,r.progress_mode,w.category,e.position_scaled,e.completion_kind,
            lag(e.position_scaled) OVER (PARTITION BY e.round_id ORDER BY e.event_order) AS previous
        FROM events e JOIN rounds r USING(work_id,round_id) JOIN works w USING(work_id) WHERE e.work_id=+?1 AND e.kind='progress')
        SELECT EXISTS(SELECT 1 FROM ordered WHERE unit_label IS NULL OR position_scaled<=previous OR position_scaled>target_scaled OR
            (position_scaled%10<>0 AND NOT(category='game' AND unit_label IN ('小时','分钟','秒'))) OR
            (progress_mode='fixed' AND position_scaled=target_scaled AND completion_kind IS NULL) OR
            (completion_kind IS NOT NULL AND target_scaled IS NOT position_scaled))")?
        .query_row([id], |row| row.get(0))?;
    if invalid { return Err("进度与本轮单位、终点或先后顺序不一致".into()); }
    validate_times(db, id)
}

fn validate_times(db: &Connection, id: i64) -> Result<()> {
    use jiff::{Timestamp, civil::Date, tz::TimeZone};
    let mut query = db.prepare_cached("SELECT occurred_at_ms,occurred_on,event_order FROM events JOIN rounds USING(work_id,round_id)
        WHERE work_id=+?1 AND kind IN ('start','restart','progress','resume','finish','game') ORDER BY round_order,event_order")?;
    let mut rows = query.query([id])?;
    let zone = TimeZone::get("Asia/Shanghai")?;
    let mut earliest = None;
    let mut previous_order = 0;
    while let Some(row) = rows.next()? {
        let order: i64 = row.get(2)?;
        if order <= previous_order { return Err("轮次与活动顺序不一致".into()); }
        previous_order = order;
        let range = if let Some(instant) = row.get::<_,Option<i64>>(0)? {
            let time = Timestamp::from_millisecond(instant)?;
            Some((time, time))
        } else if let Some(day) = row.get::<_,Option<String>>(1)? {
            let day: Date = day.parse()?;
            let first = day.at(0,0,0,0).to_zoned(zone.clone())?.timestamp();
            let last = day.at(23,59,59,999_999_999).to_zoned(zone.clone())?.timestamp();
            Some((first, last))
        } else { None };
        if let Some((first, last)) = range {
            if earliest.is_some_and(|earliest| earliest > last) { return Err("开始、进度和完成时间顺序矛盾".into()); }
            earliest = Some(earliest.map_or(first, |time| first.max(time)));
        }
    }
    Ok(())
}

pub(super) fn decode(db: &mut Connection, id: i64, root: &Path, bytes: &[u8]) -> Result<()> {
    decode_document(db, id, root, bytes, false)
}

pub(super) fn decode_catalog(db: &mut Connection, id: i64, root: &Path, bytes: &[u8]) -> Result<()> {
    decode_document(db, id, root, bytes, true)
}

fn decode_document(db: &mut Connection, id: i64, root: &Path, bytes: &[u8], metadata_only: bool) -> Result<()> {
    let document: Document = serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes))?;
    if !matches!((document.format_version,&document.game), (1,None)|(2,Some(_))) { return Err(format!("不支持的作品格式版本 {}", document.format_version).into()); }
    if document.game.is_some() && document.work.get("category").and_then(Value::as_str) != Some("game") { return Err("仅游戏收藏支持游玩记录".into()); }
    if id <= 0 || document.work.get("work_id").and_then(Value::as_i64) != Some(id) { return Err("作品标识与文件名不符".into()); }
    validate_source_snapshot(&document.work)?;
    if document.work.get("source_snapshot_json").and_then(|snapshot| snapshot["has_cover"].as_bool()) == Some(true)
        && !document.assets.iter().any(|asset| asset.asset_key == "cover") {
        return Err("来源快照引用的封面没有对应资源".into());
    }
    let tx = db.transaction()?;
    for asset in insert_history(&tx, id, document)? {
        let path = blob_path(root, &asset.file)?;
        if path.extension().and_then(|suffix| suffix.to_str()) != Some(extension(&asset.media_type)) {
            return Err(format!("assets/{}：扩展名与媒体类型不一致",asset.file).into());
        }
        let metadata = fs::metadata(&path).map_err(|error| format!("assets/{}：{error}",asset.file))?;
        if !metadata.is_file() || metadata.len() == 0 { return Err(format!("assets/{}：资源需要非空文件",asset.file).into()); }
        let bytes = if metadata_only { asset.file.as_bytes().to_vec() } else {
            let bytes = fs::read(path).map_err(|error| format!("assets/{}：{error}",asset.file))?;
            if asset_name(&asset.media_type, &bytes) != asset.file { return Err(format!("assets/{}：内容哈希不匹配",asset.file).into()); }
            bytes
        };
        tx.execute("INSERT INTO assets(work_id,asset_key,role,media_type,source_url,content) VALUES(?1,?2,?3,?4,?5,?6)",
            params![id,asset.asset_key,asset.role,asset.media_type,asset.source_url,bytes])?;
    }
    tx.commit()?;
    Ok(())
}

fn insert_history(db: &Connection, id: i64, document: Document) -> Result<Vec<Asset>> {
    validate_source_snapshot(&document.work)?;
    insert_records(db, "works", id, vec![document.work])?;
    insert_records(db, "rounds", id, document.rounds)?;
    insert_records(db, "events", id, document.events)?;
    if let Some(game) = document.game {
        insert_records(db,"game_works",id,game.work.into_iter().collect())?;
        insert_records(db,"game_rounds",id,game.rounds)?;
        insert_records(db,"game_requests",id,game.requests)?;
        insert_records(db,"game_events",id,game.events)?;
    }
    validate_history(db, id)?;
    Ok(document.assets)
}

pub(super) fn validate_merge_history(document: &Value) -> Result<()> {
    let mut db = crate::prepare(Connection::open_in_memory()?)?;
    let tx = db.transaction()?;
    insert_history(&tx, 1, serde_json::from_value(document.clone())?)?;
    tx.commit()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{EventTime, ManualState, add_note, source::{SourceWork, collect_source}};

    #[test]
    fn reopened_round_and_legacy_archive_after_finish_survive_json() {
        use crate::lifecycle::{Action, act};
        let mut source = crate::open(Path::new(":memory:")).unwrap();
        let id = crate::collect_manual_wanted(&mut source,"twice","game","旅程").unwrap();
        let first = crate::start_round(&mut source,id,None,"start").unwrap();
        crate::set_initial_goal(&mut source,first,"小时",None).unwrap();
        crate::record_progress(&mut source,first,"half","1.5").unwrap();
        act(&mut source,id,Some(first),"archive",Action::Archive).unwrap();
        act(&mut source,id,Some(first),"restart",Action::Restart {position:"15",target:None}).unwrap();
        let next = source.query_row("SELECT round_id FROM events WHERE event_id='restart'", [], |row| row.get(0)).unwrap();
        crate::record_progress(&mut source,next,"again","2.5").unwrap();
        act(&mut source,id,Some(next),"complete",Action::Finish {position:"25",target:None}).unwrap();
        source.execute("INSERT INTO events(event_id,work_id,round_id,event_order,kind,time_precision,occurred_at_ms,submitted_at_ms)
            SELECT 'legacy-archive',work_id,round_id,event_order+1,'archive','instant',occurred_at_ms,submitted_at_ms FROM events WHERE event_id='complete'", []).unwrap();
        let root = Path::new("");
        let bytes = encode(&source,id,root).unwrap();
        let mut restored = crate::open(Path::new(":memory:")).unwrap();
        decode(&mut restored,id,root,&bytes).unwrap();
        assert_eq!(encode(&restored,id,root).unwrap(),bytes);
        restored.execute("UPDATE events SET kind='resume' WHERE event_id='legacy-archive'", []).unwrap();
        assert!(encode(&restored,id,root).is_err());
    }

    #[test]
    fn recovery_rejects_reversed_times_and_fractional_book_progress() {
        let empty = || crate::open(Path::new(":memory:")).unwrap();
        let mut source = empty();
        let id = crate::collect_manual(&mut source,"manual","book","九章",ManualState::Active {start: EventTime::Date("2024-01-01")}).unwrap();
        let round = source.query_row("SELECT round_id FROM rounds", [], |row| row.get(0)).unwrap();
        crate::set_initial_goal(&mut source,round,"章",Some("9")).unwrap();
        crate::record_progress(&mut source,round,"three","3").unwrap();
        crate::record_progress(&mut source,round,"nine","9").unwrap();
        let no_assets = Path::new("");
        let bytes = encode(&source,id,no_assets).unwrap();
        decode(&mut empty(),id,no_assets,&bytes).unwrap();
        for (field, value) in [("/events/1/position_scaled",31), ("/events/1/occurred_at_ms",0), ("/rounds/0/target_scaled",100)] {
            let mut edit: Value = serde_json::from_slice(&bytes).unwrap();
            *edit.pointer_mut(field).unwrap() = value.into();
            assert!(decode(&mut empty(),id,no_assets,&serde_json::to_vec(&edit).unwrap()).is_err(),"{field}");
        }
    }

    #[test]
    fn offline_round_trip_and_rejected_edits_preserve_the_original() {
        let root = std::env::temp_dir().join(format!("afterglow-json-codec-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir_all(root.join("assets")).unwrap();
        let mut source = crate::open(Path::new(":memory:")).unwrap();
        let id = collect_source(&mut source, &SourceWork {source_id:"bangumi", source_name:"Bangumi", category:"book", title:"同名", external_id:"0001", snapshot:r#"{"facts":[],"has_cover":true}"#}, Some(("image/jpeg", b"fixture")), ManualState::Completed {start:EventTime::Unknown,finish:EventTime::Date("2024-02-29")}).unwrap();
        add_note(&mut source, id, "感想事件", "留下的文字").unwrap();
        let bytes = encode(&source, id, &root).unwrap();
        let document: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(document["work"]["source_snapshot_json"]["has_cover"], true);
        assert!(asset_names(&source,Some(id)).unwrap().contains(document["assets"][0]["file"].as_str().unwrap()));
        assert_eq!(document["events"][1]["occurred_on"], "2024-02-29");
        let mut restored = crate::open(Path::new(":memory:")).unwrap();
        decode(&mut restored, id, &root, &bytes).unwrap();
        assert_eq!(encode(&restored, id, &root).unwrap(), bytes);
        restored.execute(r#"UPDATE works SET source_snapshot_json='{"facts":[null]}'"#, []).unwrap();
        assert!(encode(&restored, id, &root).is_err());
        let mut empty = crate::open(Path::new(":memory:")).unwrap();
        for (pointer, replacement) in [
            ("/work/work_id", serde_json::json!(id+1)),
            ("/work/category", serde_json::json!(42)),
            ("/work/source_snapshot_json", serde_json::json!({"version_hint":123})),
            ("/work/source_snapshot_json", serde_json::json!({"summary":false})),
            ("/work/source_snapshot_json/facts", serde_json::json!({})),
            ("/work/source_snapshot_json/facts", serde_json::json!([{"label":"作者"}])),
            ("/work/source_snapshot_json/facts", serde_json::json!([{"label":1,"value":"姓名"}])),
            ("/work/source_snapshot_json/facts", serde_json::json!([{"label":"作者","value":false}])),
            ("/work/source_snapshot_json/has_cover", serde_json::json!("true")),
            ("/format_version", serde_json::json!(2)),
            ("/rounds/0/outcome", serde_json::json!("open")),
            ("/rounds/0/target_scaled", serde_json::json!(10)),
            ("/events/0/event_order", serde_json::json!(4)),
            ("/events/1/occurred_on", serde_json::json!("2023-02-29")),
            ("/assets", serde_json::json!([])),
            ("/assets/0/file", serde_json::json!("../settings.json")),
        ] {
            let mut edit = document.clone();
            *edit.pointer_mut(pointer).unwrap() = replacement;
            let edited = serde_json::to_vec(&edit).unwrap();
            assert!(decode_catalog(&mut empty,id,&root,&edited).is_err(), "{pointer}");
            assert!(decode(&mut empty,id,&root,&edited).is_err(), "{pointer}");
        }
        let mut extra = document.clone();
        extra["events"][0]["new_field"] = true.into();
        assert!(decode(&mut empty,id,&root,&serde_json::to_vec(&extra).unwrap()).is_err());
        std::fs::write(root.join("assets").join(document["assets"][0]["file"].as_str().unwrap()), b"corrupt").unwrap();
        let mut catalog = crate::open(Path::new(":memory:")).unwrap();
        decode_catalog(&mut catalog,id,&root,&bytes).unwrap();
        let asset_file = document["assets"][0]["file"].as_str().unwrap();
        assert_eq!(catalog.query_row("SELECT asset_key,length(content) FROM assets WHERE work_id=?1",[id],|row| Ok((row.get::<_,String>(0)?,row.get::<_,i64>(1)?))).unwrap(), ("cover".to_string(), asset_file.len() as i64));
        assert!(decode(&mut empty, id, &root, &bytes).is_err());
        assert_eq!(empty.query_row("SELECT count(*) FROM works", [], |row| row.get::<_,i64>(0)).unwrap(), 0);
        std::fs::remove_dir_all(root).unwrap();
    }
}
