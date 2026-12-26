//! Offline planning for normalized CSV and external collections.
//! Keep the plan with the original `export_sync_with_id` snapshot. Resolve it once,
//! then pass both bundles to `Library::apply_import`, including for an empty diff.

mod csv;
pub use csv::{CsvExportRow, EryouProjection, extract_csv_export_rows, project_eryou};

use super::{
    codec, digest,
    sync::{Bundle, identity, normalize_work},
};
use crate::{EventTime, Result, source::SourceWork};
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

pub struct ImportRoundSpec<'a> {
    pub start: EventTime<'a>,
    pub finish: Option<EventTime<'a>>,
    /// None disables progress. Some(0) starts a percentage round without a progress event.
    pub progress_percent: Option<u8>,
    pub progress_at_ms: Option<i64>,
}

/// Supply either a stable manual creation key or a source. The host validates
/// the provider's identifiers and supplies only public bibliographic metadata.
pub struct ImportRecord<'a> {
    pub category: &'a str,
    pub title: &'a str,
    pub creation_request_id: Option<&'a str>,
    pub source: Option<SourceWork<'a>>,
    pub manual_details: Option<Value>,
    pub created_at_ms: i64,
    pub archived: bool,
    /// Oldest first, empty for wanted. Only the final round can be open.
    pub rounds: Vec<ImportRoundSpec<'a>>,
    /// Original decoded cells in header order, for exact same-library matching.
    pub csv_fields: Option<&'a [String; 24]>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ImportDecision {
    Apply,
    MetadataOnly,
    Advance,
    Skip,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImportResult {
    Added,
    Updated,
    Identical,
    Duplicate,
    Conflict,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImportState {
    Wanted,
    Active,
    Completed,
}

pub struct ImportRow {
    /// Zero-based input index as a string. Valid only inside this frozen plan.
    pub id: String,
    pub result: ImportResult,
    pub reason: Option<&'static str>,
    pub allowed: Vec<ImportDecision>,
    pub default_decision: ImportDecision,
    pub before: Option<ImportState>,
    pub after: ImportState,
    pub before_percent: Option<u8>,
    pub after_percent: Option<u8>,
    key: String,
    candidate: Value,
}

struct PlanData {
    fingerprint: String,
    rows: Vec<ImportRow>,
}

/// Owns all candidates so the host can drop the parsed CSV or network response.
pub struct BatchImportPlan(Result<PlanData>);

impl BatchImportPlan {
    fn data(&self) -> Result<&PlanData> {
        self.0.as_ref().map_err(|error| error.to_string().into())
    }

    /// Rows follow the input order. Invalid normalized input fails the preview.
    pub fn rows(&self) -> Result<&[ImportRow]> {
        Ok(&self.data()?.rows)
    }
}

fn event_id(key: &str, round: &str, action: &str, position: Option<i64>, at: Option<i64>) -> String {
    let input = json!(["afterglow-import-v1", key, round, action, position, at]);
    format!("import:{}", digest(input.to_string().as_bytes()))
}

fn new_document(db: &mut Connection, record: &ImportRecord<'_>) -> Result<(String, Value)> {
    // Every candidate uses work 1. Roll back after encoding to reuse the schema
    // without sharing unique keys or round numbers between independent rows.
    let tx = db.transaction()?;
    let source = record.source.as_ref();
    if let Some(work) = source {
        if work.category != record.category || work.title != record.title || record.rounds.len() > 1 {
            return Err("来源身份、标题或初始轮次不一致".into());
        }
        let snapshot: Value = serde_json::from_str(work.snapshot)?;
        if snapshot["has_cover"] == true {
            return Err("批量导入未提供封面资源".into());
        }
    }
    tx.execute(
        "INSERT INTO works(work_id,category,title,creation_request_id,created_at_ms,archived_at_ms,
        source_id,external_id,source_name,source_snapshot_json,snapshot_at_ms,manual_details_json)
        VALUES(1,?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
        params![
            record.category,
            record.title.trim(),
            record.creation_request_id,
            record.created_at_ms,
            record.archived.then_some(0),
            source.map(|s| s.source_id),
            source.map(|s| s.external_id),
            source.map(|s| s.source_name),
            source.map(|s| s.snapshot),
            source.map(|_| 0),
            record.manual_details.as_ref().map(Value::to_string)
        ],
    )?;
    let key = identity(&json!({"work":{
        "creation_request_id":record.creation_request_id, "category":record.category,
        "source_id":source.map(|s| s.source_id), "external_id":source.map(|s| s.external_id)
    }}))?;
    let mut order = 0;
    let mut append = |round: Option<usize>,
                      token: &str,
                      kind: &str,
                      time: EventTime,
                      position: Option<i64>|
     -> Result<()> {
        let (precision, instant, date) = match time {
            EventTime::Instant(ms) => ("instant", Some(ms), None),
            EventTime::Date(day) => ("date", None, Some(day)),
            EventTime::Unknown => ("unknown", None, None),
        };
        order += 1;
        let id = event_id(
            &key,
            token,
            kind,
            position,
            instant.filter(|_| kind == "progress"),
        );
        tx.execute("INSERT INTO events(event_id,work_id,round_id,event_order,kind,time_precision,
            occurred_at_ms,occurred_on,submitted_at_ms,position_scaled,completion_kind)
            VALUES(?1,1,?2,?3,?4,?5,?6,?7,0,?8,CASE WHEN ?4='finish' THEN 'manual' WHEN ?8=1000 THEN 'reached' END)",
            params![id, round.map(|n| n as i64), order, kind, precision, instant, date, position])?;
        Ok(())
    };
    let mut starts = BTreeMap::new();
    for (index, spec) in record.rounds.iter().enumerate() {
        let round = index + 1;
        let percent = spec.progress_percent;
        let mut at = spec.progress_at_ms;
        if let (Some(100), Some(EventTime::Instant(finish))) = (percent, spec.finish) {
            if at.is_some_and(|time| time != finish) {
                return Err("达标时间和完成时间不一致".into());
            }
            at = Some(finish);
        }
        let reached = percent == Some(100) && at.is_some();
        let completed = reached || spec.finish.is_some();
        let fixed = percent.is_some() && (reached || !completed);
        if percent.is_some_and(|p| p > 100)
            || (matches!(percent, Some(1..=99)) && (at.is_none() || completed))
            || (percent == Some(100) && !completed)
            || (percent.is_none() && at.is_some())
            || (percent == Some(0) && completed)
            || (reached && matches!(spec.finish, Some(EventTime::Date(_))))
            || (completed && record.archived && round == record.rounds.len())
        {
            return Err("轮次进度、时间、完成或归档状态矛盾".into());
        }
        let outcome = if completed { "completed" } else { "open" };
        tx.execute(
            "INSERT INTO rounds(round_id,work_id,round_order,outcome,progress_mode,unit_label,target_scaled)
            VALUES(?1,1,?1,?2,?3,?4,?5)",
            params![
                round as i64,
                outcome,
                if fixed { "fixed" } else { "off" },
                fixed.then_some("%"),
                fixed.then_some(1000)
            ],
        )?;
        let token = if source.is_some() {
            "first".to_owned()
        } else {
            // Sync aligns by start ID. Inserting an older round must not renumber later starts.
            let start = match spec.start {
                EventTime::Instant(ms) => ms.to_string(),
                EventTime::Date(day) => day.to_owned(),
                EventTime::Unknown => "unknown".to_owned(),
            };
            let ordinal = starts.entry(start.clone()).or_insert(0);
            *ordinal += 1;
            format!("{start}:{ordinal}")
        };
        append(Some(round), &token, "start", spec.start, None)?;
        if let (Some(p @ 1..=100), Some(ms)) = (percent, at) {
            append(
                Some(round),
                &token,
                "progress",
                EventTime::Instant(ms),
                Some(i64::from(p) * 10),
            )?;
        } else if let Some(finish) = spec.finish {
            append(Some(round), &token, "finish", finish, None)?;
        }
    }
    if record.archived {
        let round = (!record.rounds.is_empty()).then_some(record.rounds.len());
        append(round, "", "archive", EventTime::Instant(0), None)?;
    }
    let mut doc = serde_json::from_slice(&codec::encode_catalog(&tx, 1)?)?;
    normalize_work(&mut doc)?;
    tx.rollback()?;
    Ok((key, doc))
}

fn events(doc: &Value) -> &[Value] {
    doc["events"].as_array().unwrap()
}

fn rounds(doc: &Value) -> &[Value] {
    doc["rounds"].as_array().unwrap()
}

fn state(doc: &Value) -> ImportState {
    match rounds(doc).last() {
        None => ImportState::Wanted,
        Some(round) if round["outcome"] == "open" => ImportState::Active,
        Some(_) => ImportState::Completed,
    }
}

fn percent(doc: &Value) -> Option<u8> {
    let round = rounds(doc).last()?;
    if round["unit_label"] != "%" || round["target_scaled"] != 1000 || round["progress_mode"] != "fixed" {
        return None;
    }
    let position = events(doc)
        .iter()
        .rev()
        .find(|e| e["round_id"] == round["round_id"] && e["kind"] == "progress")
        .and_then(|e| e["position_scaled"].as_i64())
        .unwrap_or(0);
    Some((position / 10) as u8)
}

fn nonempty(value: &Value) -> bool {
    !value.is_null() && !value.as_str().is_some_and(|text| text.trim().is_empty())
}

fn fill_metadata(work: &mut Value, incoming: &Value) {
    if !work["source_id"].is_null() {
        let target = &mut work["source_snapshot_json"];
        let source = &incoming["source_snapshot_json"];
        for field in ["version_hint", "summary"] {
            if !nonempty(&target[field]) && nonempty(&source[field]) {
                target[field] = source[field].clone();
            }
        }
        if let Some(facts) = source["facts"].as_array() {
            for fact in facts.iter().filter(|f| nonempty(&f["value"])) {
                if target["facts"].is_null() {
                    target["facts"] = json!([]);
                }
                let existing = target["facts"].as_array_mut().unwrap();
                match existing.iter_mut().find(|f| f["label"] == fact["label"]) {
                    Some(old) if !nonempty(&old["value"]) => old["value"] = fact["value"].clone(),
                    None => existing.push(fact.clone()),
                    _ => {}
                }
            }
        }
    } else if let Some(facts) = incoming["manual_details_json"]["eryou"]["facts"].as_object() {
        let details = &mut work["manual_details_json"];
        let old = &details["eryou"]["facts"];
        if (!details["eryou"].is_null() && !details["eryou"].is_object())
            || (!old.is_null() && !old.is_object())
        {
            return;
        }
        for (field, value) in facts {
            if !nonempty(&details["eryou"]["facts"][field]) && nonempty(value) {
                details["eryou"]["facts"][field] = value.clone();
            }
        }
    }
}

fn same_time(old: &Value, input: &Value) -> bool {
    input["time_precision"] == "unknown"
        || (old["occurred_at_ms"] == input["occurred_at_ms"] && old["occurred_on"] == input["occurred_on"])
}

// Returns the one progress event that may be appended, or a reason to keep local history.
fn advance<'a>(old: &Value, input: &'a Value) -> std::result::Result<Option<&'a Value>, &'static str> {
    if old["work"]["archived_at_ms"].is_null() != input["work"]["archived_at_ms"].is_null()
        || rounds(old).len() != rounds(input).len()
    {
        return Err("本地归档状态或轮次不同");
    }
    let boundaries = |event: &&Value| event["kind"] == "start" || event["kind"] == "restart";
    if events(old)
        .iter()
        .filter(boundaries)
        .zip(events(input).iter().filter(boundaries))
        .any(|(a, b)| !same_time(a, b))
    {
        return Err("起始时间不同");
    }
    if let Some(next) = percent(input) {
        let current = percent(old).ok_or("本地进度单位或目标不同")?;
        if next < current {
            return Err("远端进度落后");
        }
        if next > current {
            let paused = events(old)
                .iter()
                .rev()
                .find(|e| {
                    matches!(
                        e["kind"].as_str(),
                        Some("archive" | "resume" | "start" | "restart")
                    )
                })
                .is_some_and(|e| e["kind"] == "archive");
            if !old["work"]["archived_at_ms"].is_null()
                || rounds(old).len() != 1
                || state(old) != ImportState::Active
                || paused
            {
                return Err("仅可推进未暂停的首个开放轮次");
            }
            let progress = events(input).iter().find(|e| e["kind"] == "progress").unwrap();
            if events(old).iter().any(|e| e["event_id"] == progress["event_id"]) {
                return Err("相同事件标识已有不同的本地进度");
            }
            let at = progress["occurred_at_ms"].as_i64().unwrap();
            let day = csv::day(
                &jiff::tz::TimeZone::get("Asia/Shanghai").map_err(|_| "无法校验进度日期")?,
                &progress["occurred_at_ms"],
            );
            if events(old).iter().any(|e| {
                e["occurred_at_ms"].as_i64().is_some_and(|ms| ms > at)
                    || e["occurred_on"].as_str().is_some_and(|date| date > day.as_str())
            }) {
                return Err("进度时间早于本地活动");
            }
            return Ok(Some(progress));
        }
    }
    let finishes = |event: &&Value| !event["completion_kind"].is_null();
    if state(old) != state(input)
        || rounds(old)
            .iter()
            .zip(rounds(input))
            .any(|(a, b)| a["outcome"] != b["outcome"])
        || events(old)
            .iter()
            .filter(finishes)
            .zip(events(input).iter().filter(finishes))
            .any(|(a, b)| !same_time(a, b))
    {
        return Err("本地状态或完成时间不同");
    }
    Ok(None)
}

impl ImportRow {
    fn conflict(&mut self, reason: &'static str) {
        self.result = ImportResult::Conflict;
        self.reason = Some(reason);
        self.default_decision = ImportDecision::Skip;
    }

    fn compare(&mut self, old: &Value) -> Result<()> {
        self.before = Some(state(old));
        self.before_percent = percent(old);
        let input = &self.candidate;
        if old["work"]["category"] != input["work"]["category"]
            || old["work"]["title"] != input["work"]["title"]
        {
            self.conflict("同一标识的标题或分类不同");
            return Ok(());
        }
        let mut merged = old.clone();
        fill_metadata(&mut merged["work"], &input["work"]);
        let metadata = merged["work"] != old["work"];
        if metadata {
            self.allowed.push(ImportDecision::MetadataOnly);
            self.default_decision = ImportDecision::MetadataOnly;
            self.result = ImportResult::Updated;
        }
        match advance(old, input) {
            Ok(Some(progress)) => {
                let mut event = progress.clone();
                let last = events(old).last().unwrap()["event_order"].as_i64().unwrap();
                event["event_order"] = last.checked_add(1).ok_or("事件序号已耗尽")?.into();
                event["round_id"] = old["rounds"][0]["round_id"].clone();
                merged["events"].as_array_mut().unwrap().push(event);
                merged["rounds"][0]["outcome"] = input["rounds"][0]["outcome"].clone();
                codec::validate_merge_history(&merged)?;
                self.allowed.push(ImportDecision::Advance);
                self.default_decision = ImportDecision::Advance;
                self.result = ImportResult::Updated;
                let local_activity = events(old).iter().any(|e| {
                    let kind = e["kind"].as_str().unwrap();
                    let position = e["position_scaled"].as_i64();
                    let instant = e["occurred_at_ms"].as_i64().filter(|_| kind == "progress");
                    !matches!(kind, "start" | "progress")
                        || e["event_id"] != event_id(&self.key, "first", kind, position, instant)
                });
                if local_activity {
                    self.conflict("本轮含本地活动，请确认推进");
                }
            }
            Ok(None) => {
                if old["work"]["source_id"].is_null()
                    && merged["work"]["manual_details_json"]["eryou"]
                        != input["work"]["manual_details_json"]["eryou"]
                {
                    self.conflict("二酉资料与本地不同");
                }
            }
            Err(reason) => self.conflict(reason),
        }
        self.candidate = merged;
        Ok(())
    }
}

fn title_key(doc: &Value) -> (String, String) {
    let work = &doc["work"];
    let title = work["title"]
        .as_str()
        .unwrap()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    (
        work["category"].as_str().unwrap().to_owned(),
        title.to_lowercase(),
    )
}

fn fingerprint(local: &Bundle) -> Result<String> {
    Ok(digest(&serde_json::to_vec(local.works())?))
}

pub fn plan_batch_import(local: &Bundle, records: &[ImportRecord<'_>]) -> BatchImportPlan {
    BatchImportPlan(plan(local, records))
}

fn plan(local: &Bundle, records: &[ImportRecord<'_>]) -> Result<PlanData> {
    let mut db = crate::prepare(Connection::open_in_memory()?)?;
    let mut rows = Vec::with_capacity(records.len());
    let mut groups = BTreeMap::<String, Vec<usize>>::new();
    let mut titles: BTreeSet<_> = local.works().values().map(title_key).collect();
    let mut exported = BTreeMap::new();
    if records.iter().any(|r| r.csv_fields.is_some()) {
        for (key, row) in local.works().keys().zip(extract_csv_export_rows(local)) {
            if exported.insert(row.fields[23].clone(), (key, row)).is_some() {
                return Err("本地导出标识重复".into());
            }
        }
    }
    for (index, record) in records.iter().enumerate() {
        let csv_match = record.csv_fields.and_then(|fields| {
            exported
                .get(&fields[23])
                .map(|(key, row)| (*key, row.matches(fields)))
        });
        let (key, candidate) = match csv_match {
            Some((key, true)) => (key.clone(), Value::Null),
            _ => new_document(&mut db, record)?,
        };
        let after = if candidate.is_null() {
            &local.works()[&key]
        } else {
            &candidate
        };
        let mut row = ImportRow {
            id: index.to_string(),
            result: ImportResult::Identical,
            reason: None,
            allowed: vec![ImportDecision::Skip],
            default_decision: ImportDecision::Skip,
            before: None,
            before_percent: None,
            after: state(after),
            after_percent: percent(after),
            key,
            candidate,
        };
        if let Some((export_key, false)) = csv_match
            && export_key != &row.key
        {
            row.conflict("导出标识相同但内容已改变");
            row.key = export_key.clone();
        }
        groups.entry(row.key.clone()).or_default().push(index);
        rows.push(row);
    }
    for indices in groups.values() {
        let first = indices[0];
        let different = indices.iter().skip(1).any(|&i| {
            rows[i].candidate != rows[first].candidate || records[i].csv_fields != records[first].csv_fields
        });
        if different {
            for &i in indices {
                rows[i].conflict("同批相同标识的内容不同");
            }
            continue;
        }
        for &i in &indices[1..] {
            rows[i].result = ImportResult::Duplicate;
            rows[i].reason = Some("批内重复");
        }
        let row = &mut rows[first];
        if row.result == ImportResult::Conflict {
            continue;
        }
        if let Some(old) = local.works().get(&row.key) {
            if row.candidate.is_null() || row.candidate == *old {
                row.before = Some(row.after);
                row.before_percent = row.after_percent;
            } else {
                row.compare(old)?;
                if records[first].csv_fields.is_some() && row.result == ImportResult::Updated {
                    row.conflict("二酉资料有变化，请确认补全");
                }
            }
        } else {
            row.allowed.push(ImportDecision::Apply);
            row.default_decision = ImportDecision::Apply;
            row.result = ImportResult::Added;
            if !titles.insert(title_key(&row.candidate)) {
                row.conflict("同分类已有同名作品，确认后另建");
            }
        }
    }
    Ok(PlanData {
        fingerprint: fingerprint(local)?,
        rows,
    })
}

/// Omitted choices use the preview default. Advance also fills missing metadata.
/// No disk writes occur here. Always let apply_import recheck the live library.
pub fn build_merged_bundle(
    local: &Bundle,
    plan: &BatchImportPlan,
    decisions: &BTreeMap<String, ImportDecision>,
    submitted_at_ms: i64,
) -> Result<Bundle> {
    let data = plan.data()?;
    if data.fingerprint != fingerprint(local)? {
        return Err("导入预览已过期".into());
    }
    let mut works = local.works().clone();
    let mut selected = 0;
    for row in &data.rows {
        let choice = match decisions.get(&row.id) {
            Some(decision) => {
                selected += 1;
                *decision
            }
            None => row.default_decision,
        };
        if !row.allowed.contains(&choice) {
            return Err("导入选择无效".into());
        }
        if choice == ImportDecision::Skip {
            continue;
        }
        let mut doc = row.candidate.clone();
        let prior = local.works().get(&row.key);
        if let Some(old) = prior {
            if choice == ImportDecision::MetadataOnly {
                doc["events"] = old["events"].clone();
                doc["rounds"] = old["rounds"].clone();
            }
        } else if !doc["work"]["archived_at_ms"].is_null() {
            doc["work"]["archived_at_ms"] = submitted_at_ms.into();
        }
        if !doc["work"]["source_id"].is_null() && prior.is_none_or(|old| old["work"] != doc["work"]) {
            doc["work"]["snapshot_at_ms"] = submitted_at_ms.into();
        }
        let start = prior.map_or(0, |old| events(old).len());
        for event in &mut doc["events"].as_array_mut().unwrap()[start..] {
            event["submitted_at_ms"] = submitted_at_ms.into();
            if event["kind"] == "archive" {
                event["occurred_at_ms"] = submitted_at_ms.into();
            }
        }
        if identity(&doc)? != row.key {
            return Err("导入身份不一致".into());
        }
        works.insert(row.key.clone(), doc);
    }
    if selected != decisions.len() {
        return Err("导入选择包含未知行".into());
    }
    let mut ids = BTreeSet::new();
    for event in works.values().flat_map(events) {
        if !ids.insert(event["event_id"].as_str().unwrap()) {
            return Err("导入事件标识重复".into());
        }
    }
    Ok(Bundle::from_parts(works, local.assets().clone()))
}
