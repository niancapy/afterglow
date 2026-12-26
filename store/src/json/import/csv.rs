use super::{Bundle, Value, digest, event_id, events, json, rounds};
use jiff::{Timestamp, tz::TimeZone};
use std::collections::BTreeMap;

pub struct EryouProjection {
    pub version_hint: Option<String>,
    pub summary: Option<String>,
    pub facts: Vec<(&'static str, String)>,
}

fn text(value: &Value) -> &str {
    value
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_default()
}

fn count(value: &Value, allow_zero: bool) -> String {
    value
        .as_u64()
        .or_else(|| text(value).parse().ok())
        .filter(|n| allow_zero || *n > 0)
        .map(|n| n.to_string())
        .unwrap_or_default()
}

fn release(facts: &Value) -> &str {
    facts["releaseDate"]
        .as_str()
        .unwrap_or_else(|| text(&facts["releaseRaw"]))
}

/// Pass the decoded manual_details_json from the shelf/detail query.
/// Old manual objects may contain arbitrary keys and types.
pub fn project_eryou(category: &str, manual_details: &Value) -> Option<EryouProjection> {
    let facts = &manual_details["eryou"]["facts"];
    facts.as_object()?;
    let credits = text(&facts["credits"]);
    let production = text(&facts["production"]);
    let hint = [credits, production]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
    let book = category == "book";
    let fields = [
        ("副标题", text(&facts["subtitle"]).to_owned()),
        (if book { "作者" } else { "作者/演员/歌手" }, credits.to_owned()),
        (
            if book {
                "出版社"
            } else {
                "出版社/导演/编剧"
            },
            production.to_owned(),
        ),
        ("译者", text(&facts["translators"]).to_owned()),
        ("出版发行日期", release(facts).to_owned()),
        ("页数", count(&facts["pages"], false)),
        ("时长(分钟)", count(&facts["minutes"], false)),
        ("集数", count(&facts["episodes"], false)),
    ];
    Some(EryouProjection {
        version_hint: (!hint.is_empty()).then_some(hint),
        summary: facts["summary"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .map(str::to_owned),
        facts: fields
            .into_iter()
            .filter(|(_, value)| !value.is_empty())
            .collect(),
    })
}

/// Raw text cells in the frozen 二酉 header order. Use protected_fields before CSV quoting.
pub struct CsvExportRow {
    pub category: String,
    pub fields: [String; 24],
    pub stopped_rounds: usize,
}

impl CsvExportRow {
    pub fn protected_fields(&self) -> [String; 24] {
        self.fields.each_ref().map(|cell| {
            if cell.starts_with(['\t', '\r']) || cell.trim_start().starts_with(['=', '+', '-', '@']) {
                format!("'{cell}")
            } else {
                cell.clone()
            }
        })
    }

    pub(super) fn matches(&self, fields: &[String; 24]) -> bool {
        self.fields == *fields || self.protected_fields() == *fields
    }
}

fn export_id(key: &str, original: &str) -> String {
    if original.len() == 24
        && original
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        original.to_owned()
    } else {
        digest(json!(["afterglow-csv-v1", key]).to_string().as_bytes())[..24].to_owned()
    }
}

pub(super) fn day(zone: &TimeZone, ms: &Value) -> String {
    ms.as_i64()
        .and_then(|ms| Timestamp::from_millisecond(ms).ok())
        .map(|ts| zone.to_datetime(ts).date().to_string())
        .unwrap_or_default()
}

fn export_row(zone: &TimeZone, key: &str, doc: &Value) -> CsvExportRow {
    let work = &doc["work"];
    let category = text(&work["category"]);
    let source = &work["source_snapshot_json"];
    let details = &work["manual_details_json"]["eryou"];
    let facts = &details["facts"];
    let origin = &details["origin"];
    let personal = &details["personal"];
    let mut fields: [String; 24] = Default::default();
    fields[0] = text(&work["title"]).into();
    fields[1] = text(&facts["subtitle"]).into();
    fields[2] = text(&facts["credits"]).into();
    fields[3] = text(&facts["production"]).into();
    fields[4] = text(&facts["translators"]).into();
    fields[5] = release(facts).into();
    let original = text(&details["originalType"]);
    fields[6] = match (category, original) {
        ("book", "图书" | "书籍")
        | ("screen", "影视" | "电影" | "剧集" | "番剧" | "动漫" | "演出")
        | ("game", "娱乐" | "游戏") => original,
        ("book", _) => "图书",
        ("screen", _) => "影视",
        _ => "娱乐",
    }
    .into();
    fields[7] = if work["archived_at_ms"].is_null() {
        "正常"
    } else if details["originalStatus"] == "放弃"
        && events(doc)
            .iter()
            .rev()
            .find(|event| event["kind"] == "archive")
            .is_some_and(|e| e["event_id"] == event_id(key, "", "archive", None, None))
    {
        "放弃"
    } else {
        "归档"
    }
    .into();
    fields[8] = text(&personal["ratingRaw"]).into();
    let mut notes = 0;
    let mut dates = BTreeMap::<i64, (String, String)>::new();
    for event in events(doc) {
        if event["kind"] == "note" {
            notes += 1;
        }
        let start = matches!(event["kind"].as_str(), Some("start" | "restart"));
        if start || !event["completion_kind"].is_null() {
            let dates = dates.entry(event["round_id"].as_i64().unwrap()).or_default();
            let date = event["occurred_on"]
                .as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| day(zone, &event["occurred_at_ms"]));
            if start {
                dates.0 = date;
            } else {
                dates.1 = date;
            }
        }
    }
    let mut periods = Vec::new();
    for round in rounds(doc).iter().rev().filter(|r| r["outcome"] != "stopped") {
        let (start, finish) = &dates[&round["round_id"].as_i64().unwrap()];
        if periods.is_empty() {
            fields[9] = start.clone();
            fields[10] = finish.clone();
        }
        let end = if round["outcome"] == "open" {
            "至今"
        } else {
            finish.as_str()
        };
        periods.push(format!("{start}~{end}"));
    }
    fields[11] = periods.len().to_string();
    fields[12] = periods.join("; ");
    fields[13] = text(&personal["tagsRaw"]).into();
    fields[14] = match work["source_id"].as_str() {
        Some("weread") => "wx-read",
        Some(id) => id,
        None => text(&origin["sourceHint"]),
    }
    .into();
    fields[15] = text(&personal["channel"]).into();
    // No asset paths or temporary provider URLs in the cover column.
    fields[17] = text(&facts["summary"]).into();
    fields[18] = count(&facts["pages"], false);
    fields[19] = count(&facts["minutes"], false);
    fields[20] = count(&facts["episodes"], false);
    fields[21] = count(&personal["reportedNoteCount"], true);
    if notes > 0 || fields[21].is_empty() {
        fields[21] = notes.to_string();
    }
    fields[22] = day(zone, &work["created_at_ms"]);
    fields[23] = export_id(key, text(&origin["recordId"]));
    if !source.is_null() {
        fields[17] = text(&source["summary"]).into();
        for fact in source["facts"].as_array().into_iter().flatten() {
            let index = match text(&fact["label"]) {
                "副标题" => 1,
                "作者" | "演员" | "歌手" | "作者/演员/歌手" => 2,
                "出版社" | "导演" | "编剧" | "出版社/导演/编剧" => 3,
                "译者" => 4,
                "出版日期" | "出版时间" | "发行日期" | "出版发行日期" => 5,
                "页数" => 18,
                "时长(分钟)" => 19,
                "集数" => 20,
                _ => continue,
            };
            if fields[index].is_empty() {
                fields[index] = if index >= 18 {
                    count(&fact["value"], false)
                } else {
                    text(&fact["value"]).into()
                };
            }
        }
    }
    CsvExportRow {
        category: category.to_owned(),
        fields,
        stopped_rounds: rounds(doc).len() - periods.len(),
    }
}

/// Input must be a validated, normalized Bundle. BTreeMap order is the export order.
pub fn extract_csv_export_rows(bundle: &Bundle) -> Vec<CsvExportRow> {
    let zone = TimeZone::get("Asia/Shanghai").expect("validated library requires Asia/Shanghai");
    bundle
        .works()
        .iter()
        .map(|(key, doc)| export_row(&zone, key, doc))
        .collect()
}
