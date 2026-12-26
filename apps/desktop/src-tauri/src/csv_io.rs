use crate::{Library, settings::SettingsFile};
use afterglow_store::{
    EventTime,
    import::{
        BatchImportPlan, ImportDecision, ImportRecord, ImportResult, ImportRoundSpec,
        build_merged_bundle, extract_csv_export_rows, plan_batch_import,
    },
    json::sync::{ApplyOutcome, Bundle},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashSet},
    io::{Read, Write},
    sync::Mutex,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tauri::{AppHandle, State, WebviewWindow};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_fs::{FilePath, FsExt, OpenOptions};

type Result<T> = std::result::Result<T, String>;
type Fields = [String; 24];
const HEADER: [&str; 24] = [
    "标题",
    "副标题",
    "作者/演员/歌手",
    "出版社/导演/编剧",
    "译者",
    "出版发行日期",
    "类型",
    "状态",
    "评分",
    "开始时间",
    "结束时间",
    "刷数",
    "全部时间段",
    "标签",
    "来源",
    "渠道",
    "封面链接",
    "简介",
    "页数",
    "时长(分钟)",
    "集数",
    "感想条数",
    "创建时间",
    "ID",
];
const MAX_BYTES: usize = 16 * 1024 * 1024;
const MAX_ROWS: usize = 10_000;
const MAX_CELL: usize = 256 * 1024;
pub(crate) const TTL: Duration = Duration::from_secs(900);

pub(crate) fn now_ms() -> Result<i64> {
    Ok(SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| "系统时间异常")?
        .as_millis() as i64)
}

pub(crate) struct Frozen {
    pub library_id: String,
    pub expected: Bundle,
    pub plan: BatchImportPlan,
    pub at: i64,
}

impl Frozen {
    pub fn apply(
        &self,
        library: &Library,
        _settings: &SettingsFile,
        choices: &BTreeMap<String, ImportDecision>,
    ) -> Result<ApplyOutcome> {
        let next = build_merged_bundle(&self.expected, &self.plan, choices, self.at)
            .map_err(|_| "导入选择或作品数据无效，请重新预览")?;
        if next != self.expected {
            crate::backup::encode(&next).map_err(|_| "合并后无法导出 64 MiB 以内的收藏备份")?;
        }
        // 与 Windows 云同步共用 sync::lock 的文件和非阻塞独占锁。
        #[cfg(windows)]
        let _lock = {
            let dir = _settings.sync_dir();
            std::fs::create_dir_all(&dir).map_err(|_| "同步目录不可用")?;
            let lock = std::fs::File::options()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(dir.join("sync.lock"))
                .map_err(|_| "同步锁不可用")?;
            lock.try_lock().map_err(|_| "已有同步操作，请稍后重试")?;
            lock
        };
        library
            .apply_import(&self.library_id, &self.expected, &next)
            .map_err(|e| e.to_string())
    }
}

#[derive(Serialize)]
struct Issue {
    row: usize,
    column: Option<&'static str>,
    code: &'static str,
    message: &'static str,
}

#[derive(Clone, Serialize)]
struct Choice {
    id: &'static str,
    label: &'static str,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Decision {
    row: usize,
    id: String,
    title: String,
    reason: String,
    choices: Vec<Choice>,
    default_choice_id: &'static str,
}

#[derive(Default, Serialize)]
pub(crate) struct CsvPreview {
    token: String,
    total: usize,
    added: usize,
    updated: usize,
    skipped: usize,
    identical: usize,
    pending: usize,
    warnings: Vec<Issue>,
    decisions: Vec<Decision>,
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "camelCase", deny_unknown_fields)]
pub(crate) enum CsvResolution {
    Cancel,
    Apply { choices: BTreeMap<String, String> },
}

#[derive(Serialize)]
pub(crate) struct CsvResult {
    added: usize,
    updated: usize,
    skipped: usize,
    status: &'static str,
}

#[derive(Default, Serialize)]
pub(crate) struct CsvExport {
    rows: usize,
    warnings: Vec<Issue>,
}

fn decode(bytes: &[u8]) -> Result<String> {
    if bytes.len() > MAX_BYTES {
        return Err("CSV 超过 16 MiB".into());
    }
    if bytes.starts_with(&[255, 254, 0, 0]) || bytes.starts_with(&[0, 0, 254, 255]) {
        return Err("不支持 UTF-32".into());
    }
    let text = if bytes.starts_with(&[255, 254]) || bytes.starts_with(&[254, 255]) {
        if !bytes.len().is_multiple_of(2) {
            return Err("UTF-16 尾部不完整".into());
        }
        let units = bytes[2..]
            .chunks_exact(2)
            .map(|b| {
                if bytes[0] == 255 {
                    u16::from_le_bytes([b[0], b[1]])
                } else {
                    u16::from_be_bytes([b[0], b[1]])
                }
            })
            .collect::<Vec<_>>();
        String::from_utf16(&units).map_err(|_| "UTF-16 编码无效")?
    } else {
        std::str::from_utf8(bytes.strip_prefix(&[239, 187, 191]).unwrap_or(bytes))
            .map_err(|_| "请使用 UTF-8 或带 BOM 的 UTF-16")?
            .to_owned()
    };
    if text.len() > 32 * 1024 * 1024 || text.contains('\0') {
        return Err("CSV 含空字符或解码后超过 32 MiB".into());
    }
    Ok(text)
}

// csv 的宽松解析会吞掉未闭合引号后的记录，先逐逻辑行核对引号和宽度。
fn check_quotes(text: &str) -> Result<()> {
    let mut row = 1;
    let mut col = 1;
    let mut quoted = false;
    let mut closed = false;
    let mut start = true;
    let mut chars = text.bytes().peekable();
    while let Some(b) = chars.next() {
        if quoted {
            if b == b'"' {
                if chars.peek() == Some(&b'"') {
                    chars.next();
                } else {
                    quoted = false;
                    closed = true;
                }
            }
            continue;
        }
        match b {
            b'"' if start => {
                quoted = true;
                start = false;
            }
            b',' => {
                col += 1;
                if col > 24 {
                    return Err(format!("第 {row} 行超过 24 列"));
                }
                start = true;
                closed = false;
            }
            b'\r' | b'\n' => {
                if col > 1 || !start {
                    row += 1;
                }
                col = 1;
                start = true;
                closed = false;
            }
            _ if closed || b == b'"' => return Err(format!("第 {row} 行引号格式错误")),
            _ => start = false,
        }
    }
    if quoted {
        return Err(format!("第 {row} 行引号未闭合"));
    }
    Ok(())
}

fn parse(bytes: &[u8]) -> Result<Vec<Fields>> {
    let text = decode(bytes)?;
    check_quotes(&text)?;
    let mut reader = csv::Reader::from_reader(text.as_bytes());
    let header = reader.headers().map_err(|_| "第 1 行表头无效")?;
    if header.len() != 24 {
        return Err("第 1 行表头必须有 24 列".into());
    }
    let mut order = [0; 24];
    for (i, name) in HEADER.iter().enumerate() {
        order[i] = header
            .iter()
            .position(|s| s.trim() == *name)
            .ok_or_else(|| format!("第 1 行表头重复或缺少「{name}」"))?;
    }
    let mut rows = Vec::new();
    for (i, record) in reader.records().enumerate() {
        let row = i + 2;
        if i >= MAX_ROWS {
            return Err(format!("第 {row} 行超出 10,000 条限制"));
        }
        let record = record.map_err(|_| format!("第 {row} 行必须有 24 列"))?;
        if record.iter().any(|v| v.len() > MAX_CELL) {
            return Err(format!("第 {row} 行单元格超过 256 KiB"));
        }
        rows.push(order.map(|j| record[j].to_owned()));
    }
    Ok(rows)
}

fn category(kind: &str) -> Option<&'static str> {
    match kind {
        "图书" | "书籍" => Some("book"),
        "影视" | "电影" | "剧集" | "番剧" | "动漫" | "演出" => Some("screen"),
        "娱乐" | "游戏" => Some("game"),
        _ => None,
    }
}

fn standard_id(id: &str) -> bool {
    id.len() == 24
        && id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn identity(fields: &Fields) -> String {
    let id = fields[23].trim();
    let key = if standard_id(id) {
        json!(["eryou", id])
    } else {
        let norm = |s: &str| {
            s.split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .to_lowercase()
        };
        let kind = category(fields[6].trim()).unwrap_or(fields[6].trim());
        let year = release(fields[5].trim()).map(|s| s[..4].to_owned());
        json!([
            "weak",
            kind,
            norm(&fields[0]),
            norm(&fields[1]),
            norm(&fields[2]),
            norm(&fields[3]),
            year,
            fields[22].trim(),
            id
        ])
    };
    let digest: String = Sha256::digest(key.to_string())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("eryou:v1:{digest}")
}

pub(crate) fn day_ms(day: &str) -> Option<i64> {
    let b = day.as_bytes();
    if b.len() != 10
        || b[4] != b'-'
        || b[7] != b'-'
        || !b
            .iter()
            .enumerate()
            .all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit())
    {
        return None;
    }
    let year = day[..4].parse::<i64>().ok()?;
    let month = day[5..7].parse::<usize>().ok()?;
    let d = day[8..].parse::<i64>().ok()?;
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let lengths = [
        31,
        if leap { 29 } else { 28 },
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    if year == 0 || !(1..=12).contains(&month) || !(1..=lengths[month - 1]).contains(&d) {
        return None;
    }
    let y = year - 1;
    let days = y * 365 + y / 4 - y / 100 + y / 400 + lengths[..month - 1].iter().sum::<i64>() + d
        - 1
        - 719162;
    Some(days * 86_400_000 - 28_800_000)
}

fn release(raw: &str) -> Option<String> {
    let mut parts = raw.split('-');
    let year = parts.next()?;
    let month = parts.next();
    let day = parts.next();
    if parts.next().is_some()
        || [month, day]
            .into_iter()
            .flatten()
            .any(|s| !(1..=2).contains(&s.len()))
    {
        return None;
    }
    let full = format!(
        "{year}-{:0>2}-{:0>2}",
        month.unwrap_or("1"),
        day.unwrap_or("1")
    );
    day_ms(&full)?;
    Some(
        full[..if day.is_some() {
            10
        } else if month.is_some() {
            7
        } else {
            4
        }]
            .to_owned(),
    )
}

fn number(raw: &str) -> Option<u32> {
    raw.bytes()
        .all(|c| c.is_ascii_digit())
        .then(|| raw.parse().ok())
        .flatten()
}

fn metadata(
    cells: &[&str; 24],
    row: usize,
    at: i64,
    warnings: &mut Vec<Issue>,
) -> Result<(Value, i64)> {
    let mut warn = |index, code, message| {
        warnings.push(Issue {
            row,
            column: Some(HEADER[index]),
            code,
            message,
        })
    };
    let mut m = json!({"facts":{}});
    for (index, key) in [(6, "originalType"), (7, "originalStatus")] {
        if !cells[index].is_empty() {
            m[key] = cells[index].into();
        }
    }
    for (index, key) in [
        (1, "subtitle"),
        (2, "credits"),
        (3, "production"),
        (4, "translators"),
        (17, "summary"),
    ] {
        if !cells[index].is_empty() {
            m["facts"][key] = cells[index].into();
        }
    }
    if !cells[5].is_empty() {
        m["facts"]["releaseRaw"] = cells[5].into();
        if let Some(date) = release(cells[5]) {
            m["facts"]["releaseDate"] = date.into();
        } else {
            warn(5, "releaseRaw", "出版日期无法解析，保留原文");
        }
    }
    if matches!(cells[6], "娱乐" | "演出") {
        warn(6, "approximate", "娱乐归入游戏，演出归入影视");
    }
    for (index, key) in [(8, "ratingRaw"), (13, "tagsRaw")] {
        if !cells[index].is_empty() {
            m["personal"][key] = cells[index].into();
        }
    }
    if !cells[8].is_empty() && !cells[8].parse::<f64>().is_ok_and(f64::is_finite) {
        warn(8, "ratingRaw", "评分无法解析，保留原文");
    }
    for (index, group, key) in [
        (14, "origin", "sourceHint"),
        (15, "personal", "channel"),
        (23, "origin", "recordId"),
    ] {
        let value = cells[index];
        if value.is_empty() {
            continue;
        }
        if value.len() > 128
            || value.to_ascii_lowercase().contains("wrk-")
            || !value.chars().all(|c| {
                (if index == 23 {
                    c.is_ascii_alphanumeric()
                } else {
                    c.is_alphanumeric()
                }) || "_.-".contains(c)
            })
        {
            return Err(format!(
                "第 {row} 行「{}」不是有效的业务标识",
                HEADER[index]
            ));
        }
        m[group][key] = value.into();
    }
    if !cells[16].is_empty() {
        warn(16, "cover", "仅使用离线占位封面");
    }
    for (index, key) in [
        (18, "pages"),
        (19, "minutes"),
        (20, "episodes"),
        (21, "reportedNoteCount"),
    ] {
        if cells[index].is_empty() {
            continue;
        }
        if let Some(n) = number(cells[index]).filter(|n| *n > 0 || index == 21) {
            m[if index == 21 { "personal" } else { "facts" }][key] = n.into();
            if index == 21 && n > 0 {
                warn(index, "noteCount", "仅保留感想条数，CSV 不含正文");
            }
        } else {
            warn(index, "number", "无效数值已略过");
        }
    }
    let created = if let Some(ms) = day_ms(cells[22]) {
        m["createdOn"] = cells[22].into();
        ms
    } else {
        warn(22, "createdOn", "创建日期缺失或无效，采用导入时间");
        at
    };
    Ok((json!({"eryou":m}), created))
}

type Period<'a> = (&'a str, &'a str);
fn ordered(periods: &[Period]) -> bool {
    periods
        .windows(2)
        .all(|pair| !pair[0].1.is_empty() && pair[0].1 <= pair[1].0)
}

fn history<'a>(
    cells: &[&'a str; 24],
    row: usize,
    warnings: &mut Vec<Issue>,
    reasons: &mut Vec<&str>,
) -> Result<Vec<ImportRoundSpec<'a>>> {
    let count = if cells[11].is_empty() {
        None
    } else {
        Some(
            number(cells[11])
                .filter(|n| *n <= 256)
                .ok_or_else(|| format!("第 {row} 行刷数无效或超过 256"))?,
        )
    };
    let mut periods = Vec::new();
    if !cells[12].is_empty() {
        for part in cells[12].split(';') {
            if periods.len() == 256 {
                return Err(format!("第 {row} 行超过 256 轮"));
            }
            let Some((begin, end)) = part.split_once('~') else {
                reasons.push("时间段格式有误，仅导入资料");
                return Ok(vec![]);
            };
            let (begin, end) = (begin.trim(), end.trim());
            if day_ms(begin).is_none() || (end != "至今" && day_ms(end).is_none()) {
                reasons.push("时间段日期有误，仅导入资料");
                return Ok(vec![]);
            }
            periods.push((begin, if end == "至今" { "" } else { end }));
        }
        periods.reverse();
        if !ordered(&periods) {
            periods.reverse();
            if !ordered(&periods) {
                reasons.push("轮次重叠或未结束，仅导入资料");
                return Ok(vec![]);
            }
            warnings.push(Issue {
                row,
                column: Some(HEADER[12]),
                code: "order",
                message: "按文件中的正序导入轮次",
            });
        }
        let latest = periods.last().unwrap();
        if count.is_some_and(|n| n as usize != periods.len())
            || latest.0 != cells[9]
            || latest.1 != cells[10].trim_end_matches("至今")
        {
            warnings.push(Issue {
                row,
                column: Some(HEADER[12]),
                code: "periods",
                message: "汇总与时间段不符，按时间段导入",
            });
        }
    } else {
        let start = cells[9];
        let end = if cells[10] == "至今" { "" } else { cells[10] };
        if start.is_empty() && cells[10].is_empty() && count.unwrap_or(0) == 0 {
            return Ok(vec![]);
        }
        if count.is_some_and(|n| n > 1)
            || (start.is_empty() && end.is_empty())
            || (!start.is_empty() && day_ms(start).is_none())
            || (!end.is_empty() && day_ms(end).is_none())
        {
            reasons.push("轮次或日期不完整，仅导入资料");
            return Ok(vec![]);
        }
        if count == Some(0) {
            if start != end {
                reasons.push("零刷与日期矛盾，仅导入资料");
                return Ok(vec![]);
            }
            reasons.push("零刷与同日记录矛盾，按一轮完成导入");
        }
        periods.push((start, end));
    }
    Ok(periods
        .into_iter()
        .map(|(start, end)| {
            let start = if !end.is_empty() && start > end {
                reasons.push("起止逆序，仅保留结束日，开始日未知");
                EventTime::Unknown
            } else if start.is_empty() {
                EventTime::Unknown
            } else {
                EventTime::Date(start)
            };
            ImportRoundSpec {
                start,
                finish: (!end.is_empty()).then_some(EventTime::Date(end)),
                progress_percent: None,
                progress_at_ms: None,
            }
        })
        .collect())
}

fn plan(
    local: &Bundle,
    fields: &[Fields],
    at: i64,
    selected: &BTreeMap<String, String>,
) -> Result<(BatchImportPlan, CsvPreview)> {
    let keys = fields.iter().map(identity).collect::<Vec<_>>();
    // 导出的未知起止日和旧库自由文本可以超出新建规则，先比原样投影。
    let incoming: HashSet<_> = fields.iter().collect();
    let mut exact = HashSet::new();
    for exported in extract_csv_export_rows(local) {
        if let Some(field) = incoming.get(&exported.protected_fields()) {
            exact.insert(*field);
        }
    }
    let mut preview = CsvPreview {
        total: fields.len(),
        ..Default::default()
    };
    let mut records = Vec::new();
    let mut origins = Vec::new();
    let mut rounds_total = 0;
    for (i, field) in fields.iter().enumerate() {
        let row = i + 2;
        let cells = field.each_ref().map(|s| s.trim());
        if cells[0].is_empty() {
            preview.skipped += 1;
            preview.warnings.push(Issue {
                row,
                column: Some(HEADER[0]),
                code: "title",
                message: "标题为空，已跳过",
            });
            continue;
        }
        let id = row.to_string();
        let choice = selected.get(&id).map(String::as_str);
        let kind = category(cells[6]);
        let mut reasons = Vec::new();
        if exact.contains(field) {
            records.push(ImportRecord {
                category: kind.unwrap(),
                title: cells[0],
                creation_request_id: Some(&keys[i]),
                source: None,
                manual_details: None,
                created_at_ms: at,
                archived: false,
                rounds: vec![],
                csv_fields: Some(field),
            });
            origins.push((row, id, kind, reasons));
            continue;
        }
        if kind.is_none() {
            reasons.push("类型未知，请选择分类");
        }
        if !matches!(cells[7], "正常" | "归档" | "放弃") {
            reasons.push("状态未知，按正常处理");
        }
        if !standard_id(cells[23]) {
            preview.warnings.push(Issue {
                row,
                column: Some(HEADER[23]),
                code: "weakKey",
                message: "使用资料匹配，缺少标准二酉 ID",
            });
            if !cells[23].is_empty() {
                reasons.push("非标准二酉 ID");
            }
        }
        let (details, created) = metadata(&cells, row, at, &mut preview.warnings)?;
        let mut rounds = history(&cells, row, &mut preview.warnings, &mut reasons)?;
        rounds_total += rounds.len();
        if rounds_total > 50_000 {
            return Err(format!("第 {row} 行超出总计 50,000 轮限制"));
        }
        let mut archived = matches!(cells[7], "归档" | "放弃");
        if archived && rounds.last().is_some_and(|r| r.finish.is_some()) {
            archived = false;
            reasons.push("已完成与归档矛盾，保留完成状态");
        }
        if choice == Some("details") {
            rounds.clear();
            archived = false;
        }
        let selected_category = match choice {
            Some("screen") => "screen",
            Some("game") => "game",
            _ => "book",
        };
        records.push(ImportRecord {
            category: kind.unwrap_or(selected_category),
            title: cells[0],
            creation_request_id: Some(&keys[i]),
            source: None,
            manual_details: Some(details),
            created_at_ms: created,
            archived,
            rounds,
            csv_fields: Some(field),
        });
        origins.push((row, id, kind, reasons));
    }
    let plan = plan_batch_import(local, &records);
    let rows = plan
        .rows()
        .map_err(|_| "无法建立 CSV 预览，请检查作品资料和时间段")?;
    let mut identical = HashSet::new();
    for ((item, record), (row, id, kind, mut reasons)) in rows.iter().zip(&records).zip(origins) {
        match item.result {
            ImportResult::Identical => {
                preview.identical += 1;
                identical.insert(row);
                continue;
            }
            ImportResult::Duplicate => {
                preview.skipped += 1;
                continue;
            }
            ImportResult::Added if reasons.is_empty() => {
                preview.added += 1;
                continue;
            }
            ImportResult::Updated if reasons.is_empty() => {
                preview.updated += 1;
                continue;
            }
            _ => {}
        }
        if let Some(reason) = item.reason {
            reasons.push(reason);
        }
        let mut choices = vec![Choice {
            id: "skip",
            label: "跳过",
        }];
        for action in &item.allowed {
            match action {
                ImportDecision::Apply if kind.is_none() => choices.extend([
                    Choice {
                        id: "book",
                        label: "归入图书",
                    },
                    Choice {
                        id: "screen",
                        label: "归入影视",
                    },
                    Choice {
                        id: "game",
                        label: "归入游戏",
                    },
                ]),
                ImportDecision::Apply => {
                    choices.push(Choice {
                        id: "apply",
                        label: "按提示导入",
                    });
                    if !record.rounds.is_empty() {
                        choices.push(Choice {
                            id: "details",
                            label: "仅导入资料",
                        });
                    }
                }
                ImportDecision::MetadataOnly => choices.push(Choice {
                    id: "metadata-only",
                    label: "仅补全资料",
                }),
                ImportDecision::Advance => choices.push(Choice {
                    id: "advance",
                    label: "推进进度",
                }),
                ImportDecision::Skip => {}
            }
        }
        preview.decisions.push(Decision {
            row,
            id,
            title: fields[row - 2][0].trim().into(),
            reason: reasons.join("；"),
            choices,
            default_choice_id: "skip",
        });
    }
    preview.warnings.retain(|w| !identical.contains(&w.row));
    preview.pending = preview.decisions.len();
    Ok((plan, preview))
}

struct Import {
    window: String,
    token: String,
    expires: Instant,
    path: FilePath,
    digest: [u8; 32],
    frozen: Frozen,
    decisions: Vec<Decision>,
    row_numbers: Vec<usize>,
    total: usize,
}

#[derive(Default)]
pub(crate) struct CsvPending(Mutex<Option<Import>>);

impl CsvPending {
    fn preview(
        &self,
        window: &str,
        library: &Library,
        path: FilePath,
        data: &[u8],
    ) -> Result<CsvPreview> {
        let mut slot = self.0.lock().map_err(|_| "CSV 预览不可用")?;
        *slot = None;
        let fields = parse(data)?;
        let (library_id, expected) = library.export_sync_with_id().map_err(|e| e.to_string())?;
        let at = now_ms()?;
        let (plan, mut preview) = plan(&expected, &fields, at, &BTreeMap::new())?;
        preview.token = uuid::Uuid::new_v4().to_string();
        let row_numbers = fields
            .iter()
            .enumerate()
            .filter(|(_, f)| !f[0].trim().is_empty())
            .map(|(i, _)| i + 2)
            .collect();
        *slot = Some(Import {
            window: window.into(),
            token: preview.token.clone(),
            expires: Instant::now() + TTL,
            row_numbers,
            total: fields.len(),
            path,
            digest: Sha256::digest(data).into(),
            frozen: Frozen {
                library_id,
                expected,
                plan,
                at,
            },
            decisions: preview.decisions.clone(),
        });
        Ok(preview)
    }

    fn resolve(
        &self,
        window: &str,
        library: &Library,
        settings: &SettingsFile,
        token: &str,
        resolution: CsvResolution,
        read: impl FnOnce(FilePath) -> Result<Vec<u8>>,
    ) -> Result<Option<CsvResult>> {
        let mut import = self
            .0
            .lock()
            .map_err(|_| "CSV 预览不可用")?
            .take_if(|p| p.window == window && p.token == token)
            .filter(|p| p.expires > Instant::now())
            .ok_or("CSV 预览已过期")?;
        let CsvResolution::Apply { choices } = resolution else {
            return Ok(None);
        };
        let data = read(import.path)?;
        if Sha256::digest(&data).as_slice() != import.digest {
            return Err("CSV 文件已更改，请重新预览".into());
        }
        if choices.len() != import.decisions.len()
            || import.decisions.iter().any(|d| {
                !choices
                    .get(&d.id)
                    .is_some_and(|c| d.choices.iter().any(|v| v.id == c))
            })
        {
            return Err("请为全部待决定行选择有效处理方式".into());
        }
        let frozen = &mut import.frozen;
        if choices
            .values()
            .any(|s| matches!(s.as_str(), "details" | "screen" | "game"))
        {
            frozen.plan = plan(&frozen.expected, &parse(&data)?, frozen.at, &choices)?.0;
        }
        let mut selected = BTreeMap::new();
        let mut added = 0;
        let mut updated = 0;
        let rows = frozen.plan.rows().map_err(|_| "导入预览无效")?;
        for (row, item) in import.row_numbers.into_iter().zip(rows) {
            let choice = match choices.get(&row.to_string()).map(String::as_str) {
                Some("skip") => ImportDecision::Skip,
                Some("metadata-only") => ImportDecision::MetadataOnly,
                Some("advance") => ImportDecision::Advance,
                Some(_) => ImportDecision::Apply,
                None if item.result == ImportResult::Conflict => {
                    return Err(format!("第 {row} 行出现新冲突，请核对分类"));
                }
                None => item.default_decision,
            };
            match choice {
                ImportDecision::Apply => added += 1,
                ImportDecision::Skip => {}
                _ => updated += 1,
            }
            selected.insert(item.id.clone(), choice);
        }
        let status = match frozen.apply(library, settings, &selected)? {
            ApplyOutcome::Complete => "complete",
            ApplyOutcome::NeedsRecovery => "needsRecovery",
        };
        Ok(Some(CsvResult {
            added,
            updated,
            skipped: import.total - added - updated,
            status,
        }))
    }
}

fn read_csv<R: tauri::Runtime>(app: &AppHandle<R>, path: FilePath) -> Result<Vec<u8>> {
    let mut options = OpenOptions::new();
    options.read(true);
    let file = app
        .fs()
        .open(path, options)
        .map_err(|_| "无法打开 CSV 文件")?;
    let mut bytes = Vec::new();
    file.take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "读取 CSV 文件失败")?;
    Ok(bytes)
}

#[tauri::command(async)]
pub(crate) fn preview_csv<R: tauri::Runtime>(
    app: AppHandle<R>,
    window: WebviewWindow<R>,
    library: State<Library>,
    pending: State<CsvPending>,
) -> Result<Option<CsvPreview>> {
    let Some(path) = app
        .dialog()
        .file()
        .add_filter("CSV", &["csv"])
        .blocking_pick_file()
    else {
        return Ok(None);
    };
    let data = read_csv(&app, path.clone())?;
    pending
        .preview(window.label(), &library, path, &data)
        .map(Some)
}

#[tauri::command(async)]
pub(crate) fn resolve_csv<R: tauri::Runtime>(
    app: AppHandle<R>,
    window: WebviewWindow<R>,
    library: State<Library>,
    settings: State<SettingsFile>,
    pending: State<CsvPending>,
    token: String,
    resolution: CsvResolution,
) -> Result<Option<CsvResult>> {
    pending.resolve(
        window.label(),
        &library,
        &settings,
        &token,
        resolution,
        |path| read_csv(&app, path),
    )
}

fn encode(bundle: &Bundle, category: &str) -> Result<(Vec<u8>, CsvExport)> {
    if !matches!(category, "all" | "book" | "screen" | "game") {
        return Err("导出分类无效".into());
    }
    let mut export = CsvExport::default();
    let mut ids = HashSet::new();
    let mut writer = csv::WriterBuilder::new()
        .terminator(csv::Terminator::CRLF)
        .from_writer(vec![239, 187, 191]);
    writer
        .write_record(HEADER)
        .map_err(|_| "CSV 表头写入失败")?;
    for item in extract_csv_export_rows(bundle) {
        if !ids.insert(item.fields[23].clone()) {
            return Err("本地导出标识重复".into());
        }
        if category != "all" && category != item.category {
            continue;
        }
        let row = export.rows + 2;
        let fields = item.protected_fields();
        if export.rows >= MAX_ROWS
            || fields
                .iter()
                .any(|s| s.len() > MAX_CELL || s.contains('\0'))
        {
            return Err(format!("第 {row} 行超出 CSV 回读限制"));
        }
        if fields != item.fields {
            export.warnings.push(Issue {
                row,
                column: None,
                code: "formula",
                message: "已为可能的公式添加单引号保护",
            });
        }
        if item.stopped_rounds > 0 {
            export.warnings.push(Issue {
                row,
                column: Some(HEADER[12]),
                code: "stopped",
                message: "已略过重开的旧轮次",
            });
        }
        writer.write_record(fields).map_err(|_| "CSV 编码失败")?;
        if writer.get_ref().len() > MAX_BYTES {
            return Err("CSV 超过 16 MiB".into());
        }
        export.rows += 1;
    }
    let bytes = writer.into_inner().map_err(|_| "CSV 写入失败")?;
    if bytes.len() > MAX_BYTES {
        return Err("CSV 超过 16 MiB".into());
    }
    Ok((bytes, export))
}

#[tauri::command(async)]
pub(crate) fn export_csv<R: tauri::Runtime>(
    app: AppHandle<R>,
    library: State<Library>,
    category: Option<String>,
) -> Result<Option<CsvExport>> {
    let bundle = library.export_sync().map_err(|e| e.to_string())?;
    let (data, export) = encode(&bundle, category.as_deref().unwrap_or("all"))?;
    let Some(path) = app
        .dialog()
        .file()
        .add_filter("CSV", &["csv"])
        .set_file_name("Afterglow.csv")
        .blocking_save_file()
    else {
        return Ok(None);
    };
    #[cfg(windows)]
    {
        let path = path.into_path().map_err(|_| "保存位置无效")?;
        let dir = path.parent().ok_or("请指定保存目录")?;
        library
            .check_backup_directory(dir)
            .map_err(|_| "请在个人库之外保存 CSV")?;
        let mut file = tempfile::NamedTempFile::new_in(dir).map_err(|_| "无法创建 CSV 临时文件")?;
        file.write_all(&data)
            .and_then(|_| file.as_file().sync_all())
            .map_err(|_| "CSV 写入失败")?;
        file.persist_noclobber(path)
            .map_err(|_| "CSV 保存失败，请检查目录权限或换用新文件名")?;
    }
    #[cfg(target_os = "android")]
    {
        let mut options = OpenOptions::new();
        options.write(true).truncate(true);
        let mut file = app
            .fs()
            .open(path, options)
            .map_err(|_| "无法打开 CSV 文件")?;
        file.write_all(&data)
            .and_then(|_| file.flush())
            .map_err(|_| "CSV 写入失败，请重新导出")?;
    }
    Ok(Some(export))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(n: usize) -> Fields {
        let mut row = std::array::from_fn(|_| String::new());
        for (i, text) in [
            (1, "副题"),
            (2, "作者"),
            (3, "出版社"),
            (4, "译者"),
            (5, "2023-2-29"),
            (6, "图书"),
            (7, "正常"),
            (8, "0"),
            (11, "0"),
            (13, "标签,原样"),
            (14, "douban"),
            (15, "书店"),
            (16, "https://example.invalid/secret"),
            (17, "多行\n简介\"测试\""),
            (18, "123"),
            (19, "90"),
            (20, "13"),
            (21, "4"),
            (22, "2025-01-01"),
        ] {
            row[i] = text.into();
        }
        row[0] = format!("=书名,{n}");
        row[23] = format!("{n:024x}");
        row
    }

    fn csv(rows: &[Fields]) -> Vec<u8> {
        let mut writer = csv::Writer::from_writer(Vec::new());
        writer.write_record(HEADER).unwrap();
        for row in rows {
            writer.write_record(row).unwrap();
        }
        writer.into_inner().unwrap()
    }

    #[test]
    fn encoding_header_and_quoted_fields_are_strict() {
        let rows = [row(1)];
        let raw = csv(&rows);
        let text = std::str::from_utf8(&raw).unwrap();
        for bytes in [
            raw.clone(),
            [&[239, 187, 191][..], &raw].concat(),
            [
                vec![255, 254],
                text.encode_utf16().flat_map(u16::to_le_bytes).collect(),
            ]
            .concat(),
            [
                vec![254, 255],
                text.encode_utf16().flat_map(u16::to_be_bytes).collect(),
            ]
            .concat(),
        ] {
            assert_eq!(parse(&bytes).unwrap(), rows);
        }
        let reversed = [
            HEADER.into_iter().rev().collect::<Vec<_>>().join(","),
            ["ok"; 24].join(","),
        ]
        .join("\r\n");
        assert_eq!(parse(reversed.as_bytes()).unwrap().len(), 1);
        for bad in [
            vec![255, 254, 1],
            vec![255, 254, 0, 216],
            vec![255, 254, 0, 0],
            vec![0, 0, 254, 255],
            vec![0],
            vec![255],
        ] {
            assert!(decode(&bad).is_err());
        }
        for invalid in ["\"个人内容", "a\"b", "\"a\"b", "缺列"] {
            let bytes = format!("{}\n{invalid}", HEADER.join(","));
            let error = parse(bytes.as_bytes()).unwrap_err();
            assert!(error.contains("第 2 行") && !error.contains(invalid));
        }
        assert!(parse(HEADER.join(",").replace("副标题", "标题").as_bytes()).is_err());
        assert_eq!(release("2024-2-29").as_deref(), Some("2024-02-29"));
        assert_eq!(release("2024-2").as_deref(), Some("2024-02"));
        assert_eq!(day_ms("1970-01-01"), Some(-28_800_000));
    }

    #[test]
    fn frozen_csv_import_projection_and_protected_export_roundtrip() {
        let root = tempfile::tempdir().unwrap();
        let settings = SettingsFile::sync_fixture(root.path());
        let library = settings.library();
        let pending = CsvPending::default();
        let path = FilePath::Path(root.path().join("test.csv"));
        let mut rows = (1..=6).map(row).collect::<Vec<_>>();
        rows[0][11] = "2".into();
        rows[0][12] = "2024-03-01~至今; 2024-02-29~2024-02-29".into();
        rows[1][7] = "放弃".into();
        rows[1][12] = "2024-01-01~至今".into();
        rows[2][7] = "归档".into();
        rows[3][12] = "2025-01-02~2025-01-01".into();
        rows[4][9] = "2024-01-01".into();
        rows[4][10] = "2024-01-01".into();
        rows[5][6] = "音乐".into();
        let data = csv(&rows);
        let preview = pending
            .preview("main", &library, path.clone(), &data)
            .unwrap();
        assert_eq!((preview.added, preview.pending), (3, 3));
        assert!(preview.warnings.iter().any(|w| w.code == "releaseRaw"));
        assert_eq!(
            preview.decisions.iter().map(|d| d.row).collect::<Vec<_>>(),
            [5, 6, 7]
        );
        let resolution = serde_json::from_value(
            json!({"action":"apply","choices":{"5":"apply","6":"apply","7":"game"}}),
        )
        .unwrap();
        let result = pending
            .resolve(
                "main",
                &library,
                &settings,
                &preview.token,
                resolution,
                |_| Ok(data),
            )
            .unwrap()
            .unwrap();
        assert_eq!(
            (result.added, result.updated, result.status),
            (6, 0, "complete")
        );
        let before = library.export_sync().unwrap();
        let db = library.snapshot().unwrap().db;
        let shelf = crate::library_rows(&db, None).unwrap();
        let entry = shelf.iter().find(|e| e.title == "=书名,1").unwrap();
        assert_eq!(entry.version_hint.as_deref(), Some("作者 · 出版社"));
        assert_eq!(entry.outcome, "open");
        assert_eq!(entry.completions.len(), 1);
        assert_eq!(shelf.iter().filter(|e| e.archived).count(), 2);
        assert_eq!(shelf.iter().filter(|e| e.outcome == "completed").count(), 2);
        let detail =
            serde_json::to_value(crate::library_rows(&db, Some(entry.work_id)).unwrap()).unwrap();
        assert_eq!(detail[0]["summary"], rows[0][17]);
        assert!(
            detail[0]["facts"]
                .as_array()
                .unwrap()
                .iter()
                .any(|f| f["label"] == "页数" && f["value"] == "123")
        );
        let json = serde_json::to_string(&before).unwrap();
        assert!(!json.contains("example.invalid") && json.contains("eryou:v1:"));
        assert_eq!(encode(&before, "game").unwrap().1.rows, 1);
        let (bytes, export) = encode(&before, "all").unwrap();
        assert_eq!(export.rows, 6);
        assert!(bytes.starts_with(&[239, 187, 191]) && bytes.ends_with(b"\r\n"));
        assert!(
            parse(&bytes)
                .unwrap()
                .iter()
                .all(|r| r[0].starts_with("'="))
        );
        let preview = pending.preview("main", &library, path, &bytes).unwrap();
        assert_eq!(
            (
                preview.identical,
                preview.added,
                preview.updated,
                preview.pending
            ),
            (6, 0, 0, 0)
        );
        let resolution = CsvResolution::Apply {
            choices: BTreeMap::new(),
        };
        let summary = pending
            .resolve(
                "main",
                &library,
                &settings,
                &preview.token,
                resolution,
                |_| Ok(bytes),
            )
            .unwrap()
            .unwrap();
        assert_eq!((summary.added, summary.updated), (0, 0));
        assert_eq!(library.export_sync().unwrap(), before);
    }

    #[test]
    fn rejects_changed_file_stale_or_foreign_token_incomplete_choice_and_sync_lock() {
        let root = tempfile::tempdir().unwrap();
        let settings = SettingsFile::sync_fixture(root.path());
        let library = settings.library();
        let pending = CsvPending::default();
        let data = csv(&[row(1)]);
        let preview = || {
            pending
                .preview("main", &library, FilePath::Path("a.csv".into()), &data)
                .unwrap()
                .token
        };
        let apply = |window, token: &str, bytes: Vec<u8>| {
            pending.resolve(
                window,
                &library,
                &settings,
                token,
                CsvResolution::Apply {
                    choices: BTreeMap::new(),
                },
                |_| Ok(bytes),
            )
        };
        let token = preview();
        assert!(apply("other", &token, data.clone()).is_err());
        assert!(
            apply("main", &token, vec![])
                .err()
                .unwrap()
                .contains("更改")
        );
        assert!(apply("main", &token, data.clone()).is_err());
        let token = preview();
        pending.0.lock().unwrap().as_mut().unwrap().expires = Instant::now();
        assert!(apply("main", &token, data.clone()).is_err());
        let mut unknown = row(2);
        unknown[6] = "未知".into();
        let bytes = csv(&[unknown]);
        let token = pending
            .preview("main", &library, FilePath::Path("b.csv".into()), &bytes)
            .unwrap()
            .token;
        assert!(apply("main", &token, bytes).is_err());
        #[cfg(windows)]
        {
            std::fs::create_dir_all(settings.sync_dir()).unwrap();
            let lock = std::fs::File::create(settings.sync_dir().join("sync.lock")).unwrap();
            lock.try_lock().unwrap();
            assert!(
                apply("main", &preview(), data.clone())
                    .err()
                    .unwrap()
                    .contains("同步")
            );
        }
        assert_eq!(library.export_sync().unwrap().work_count(), 0);
    }

    #[test]
    fn mock_window_invokes_the_import_contract_without_opening_dialogs() {
        use crate::external_sync;
        let root = tempfile::tempdir().unwrap();
        let settings = SettingsFile::sync_fixture(root.path());
        let library = settings.library();
        let pending = CsvPending::default();
        let data = csv(&[row(1)]);
        let path = root.path().join("input.csv");
        std::fs::write(&path, &data).unwrap();
        let token = pending
            .preview("main", &library, FilePath::Path(path), &data)
            .unwrap()
            .token;
        let app = tauri::test::mock_builder()
            .plugin(tauri_plugin_fs::init())
            .manage(settings)
            .manage(library)
            .manage(pending)
            .manage(external_sync::ExternalImportPending::default())
            .invoke_handler(tauri::generate_handler![
                crate::csv_io::preview_csv,
                crate::csv_io::resolve_csv,
                crate::csv_io::export_csv,
                external_sync::weread_key_status,
                external_sync::save_weread_key,
                external_sync::clear_weread_key,
                external_sync::preview_external_import,
                external_sync::confirm_external_import,
                external_sync::cancel_external_import
            ])
            .build(tauri::generate_context!())
            .unwrap();
        let window = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
            .build()
            .unwrap();
        let invoke = |cmd: &str, body: Value| {
            tauri::test::get_ipc_response(
                &window,
                tauri::webview::InvokeRequest {
                    cmd: cmd.into(),
                    callback: tauri::ipc::CallbackFn(0),
                    error: tauri::ipc::CallbackFn(1),
                    url: "http://tauri.localhost".parse().unwrap(),
                    body: tauri::ipc::InvokeBody::Json(body),
                    headers: Default::default(),
                    invoke_key: tauri::test::INVOKE_KEY.into(),
                },
            )
            .map(|response| response.deserialize::<Value>().unwrap())
        };
        assert_eq!(
            invoke(
                "resolve_csv",
                json!({"token":token,"resolution":{"action":"apply","choices":{}}})
            )
            .unwrap(),
            json!({"added":1,"updated":0,"skipped":0,"status":"complete"})
        );
        assert_eq!(
            invoke("export_csv", json!({"category":"bad"})).unwrap_err(),
            "导出分类无效"
        );
        assert_eq!(
            invoke("weread_key_status", json!({})).unwrap(),
            json!({"status":"missing"})
        );
        assert_eq!(
            invoke("save_weread_key", json!({"apiKey":"wrk-fixture"})).unwrap(),
            json!({"status":"configured"})
        );
        assert_eq!(
            invoke("clear_weread_key", json!({})).unwrap(),
            json!({"status":"missing"})
        );
        assert_eq!(
            invoke("cancel_external_import", json!({"jobId":"job"})).unwrap(),
            json!({"status":"idle"})
        );
        assert_eq!(
            invoke(
                "preview_external_import",
                json!({"jobId":"job","request":{"kind":"douban","userId":"../",
            "scopes":[{"category":"book","action":"wish"}],"includeFeed":false}})
            )
            .unwrap_err(),
            "请输入有效的豆瓣 ID"
        );
        assert_eq!(
            invoke(
                "confirm_external_import",
                json!({"token":"stale","acceptPartial":false,
            "selections":[{"rowId":"0","decision":"metadata-only"}]})
            )
            .unwrap_err(),
            "导入预览已过期，请重新预览"
        );
    }
}
