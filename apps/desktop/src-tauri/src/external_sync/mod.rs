mod douban;
#[cfg(test)]
mod tests;
mod weread;

use crate::{
    Library,
    csv_io::{Frozen, TTL, now_ms},
    secret_store::{self, SecretError, SecretStatus},
    settings::SettingsFile,
};
use afterglow_store::{
    EventTime,
    import::{
        ImportDecision, ImportRecord, ImportResult, ImportRoundSpec, ImportState, plan_batch_import,
    },
    json::sync::ApplyOutcome,
    source::SourceWork,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashSet},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use tauri::{Emitter, Manager, State, WebviewWindow};

type Result<T> = std::result::Result<T, String>;
const CANCELLED: &str = "导入已取消";
const EXPIRED: &str = "导入预览已过期，请重新预览";
pub(crate) const RESTRICTED: &str = "豆瓣暂时限制访问";
const EVENT: &str = "afterglow-import-progress";

pub(crate) enum Remote<'a> {
    Gateway(&'a str, Value),
    Public(&'a douban::Page),
}

impl Remote<'_> {
    fn check_enabled(&self, prefs: &crate::settings::Preferences) -> Result<()> {
        match self {
            Self::Gateway(..) => {
                prefs.source_proxy("book", "weread")?;
            }
            Self::Public(page) => match page.url().host_str() {
                Some("book.douban.com") => {
                    prefs.source_proxy("book", "douban")?;
                }
                Some("movie.douban.com") => {
                    prefs.source_proxy("screen", "douban")?;
                }
                _ => {
                    // 游戏列表和动态仅供导入，不在在线搜索的 supports 表中。
                    let settings = serde_json::to_value(prefs).map_err(|_| "读取来源设置失败")?;
                    if settings["sourceEnabled"]["douban"] == false {
                        return Err("豆瓣已停用，请先在数据源管理中启用".into());
                    }
                    if page.url().path().ends_with("/games")
                        && settings["disabledSources"]["game"]
                            .as_array()
                            .is_some_and(|ids| ids.iter().any(|id| id == "douban"))
                    {
                        return Err("游戏分类已停用豆瓣".into());
                    }
                }
            },
        }
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "lowercase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub(crate) enum Request {
    Weread {
        include_private: bool,
    },
    Douban {
        user_id: String,
        scopes: Vec<douban::Scope>,
        include_feed: bool,
    },
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Selection {
    row_id: String,
    decision: ImportDecision,
}

#[derive(Serialize)]
pub(crate) struct KeyStatus {
    status: SecretStatus,
}

fn secret_error(e: SecretError) -> String {
    match e {
        SecretError::InvalidKey => "请输入 wrk- 开头且不超过 1024 字节的可见 ASCII 密钥",
        SecretError::Corrupt => "微信读书凭据损坏，请重新配置",
        SecretError::Unavailable => "系统凭据存储不可用，请稍后再试",
    }
    .into()
}

#[tauri::command(async)]
pub(crate) fn weread_key_status() -> Result<KeyStatus> {
    Ok(KeyStatus {
        status: secret_store::weread_key_status().map_err(secret_error)?,
    })
}

#[tauri::command(async)]
pub(crate) fn save_weread_key(
    api_key: String,
    pending: State<ExternalImportPending>,
) -> Result<KeyStatus> {
    pending.change_key(|| secret_store::save_weread_key(&api_key))
}

#[tauri::command(async)]
pub(crate) fn clear_weread_key(pending: State<ExternalImportPending>) -> Result<KeyStatus> {
    pending.change_key(secret_store::clear_weread_key)
}

#[derive(Clone, Copy)]
enum Reading {
    Wanted,
    Active,
    Finished,
    Progress(u8, Option<i64>),
}

struct Work {
    category: &'static str,
    id: String,
    title: String,
    subtitle: String,
    summary: String,
    facts: Vec<Value>,
    marked_on: Option<String>,
    state: Reading,
}

impl Work {
    fn snapshot(&self) -> String {
        json!({"category":self.category,"external_id":self.id,"title":self.title,"version_hint":self.subtitle,
            "summary":self.summary,"facts":self.facts,"has_cover":false}).to_string()
    }

    fn record<'a>(&'a self, source: &'static str, snapshot: &'a str, at: i64) -> ImportRecord<'a> {
        let mut rounds = Vec::new();
        if !matches!(self.state, Reading::Wanted) {
            let mut round = ImportRoundSpec {
                start: EventTime::Unknown,
                finish: None,
                progress_percent: None,
                progress_at_ms: None,
            };
            match self.state {
                Reading::Finished => round.finish = Some(EventTime::Unknown),
                Reading::Progress(p, ms) => {
                    round.progress_percent = Some(p);
                    round.progress_at_ms = ms;
                }
                _ => {}
            }
            rounds.push(round);
        }
        ImportRecord {
            category: self.category,
            title: &self.title,
            creation_request_id: None,
            source: Some(SourceWork {
                source_id: source,
                source_name: if source == "weread" {
                    "微信读书"
                } else {
                    "豆瓣"
                },
                external_id: &self.id,
                title: &self.title,
                category: self.category,
                snapshot,
            }),
            manual_details: None,
            created_at_ms: at,
            archived: false,
            rounds,
            csv_fields: None,
        }
    }
}

#[derive(Default)]
struct Batch {
    works: Vec<Work>,
    warnings: Vec<String>,
    partial: bool,
    skipped: usize,
    duplicates: usize,
}

impl Batch {
    fn stop(&mut self, reason: String) -> Result<()> {
        if reason == CANCELLED {
            return Err(reason);
        }
        let message = if reason == RESTRICTED {
            format!(
                "{RESTRICTED}，已保留前面拉取的 {} 条记录，可先预览合并或改用本地 CSV 导入",
                self.works.len()
            )
        } else {
            reason
        };
        if self.works.is_empty() && !message.starts_with(RESTRICTED) {
            return Err(message);
        }
        self.partial = true;
        self.warnings.push(message);
        Ok(())
    }
}

#[derive(Clone)]
struct Job {
    window: String,
    id: String,
    source: &'static str,
    cancelled: Arc<AtomicBool>,
}

impl Job {
    fn check(&self) -> Result<()> {
        if self.cancelled.load(Ordering::Acquire) {
            Err(CANCELLED.into())
        } else {
            Ok(())
        }
    }
}

struct Fetch<'a> {
    job: &'a Job,
    send: &'a mut dyn FnMut(Remote<'_>) -> Result<Vec<u8>>,
    emit: &'a dyn Fn(Value) -> Result<()>,
    interval: Duration,
    next: Instant,
    seq: u64,
}

impl Fetch<'_> {
    fn request(&mut self, remote: Remote) -> Result<Vec<u8>> {
        while let Some(wait) = self.next.checked_duration_since(Instant::now()) {
            self.job.check()?;
            std::thread::sleep(wait.min(Duration::from_millis(80)));
        }
        self.job.check()?;
        self.next = Instant::now() + self.interval;
        let response = (self.send)(remote);
        self.job.check()?;
        response
    }

    fn progress(
        &mut self,
        phase: &str,
        done: usize,
        total: Option<usize>,
        batch: &Batch,
    ) -> Result<()> {
        self.job.check()?;
        self.seq += 1;
        let unique = batch.works.len();
        (self.emit)(
            json!({"jobId":self.job.id,"source":self.job.source,"seq":self.seq,"phase":phase,
            "done":done,"total":total,"unique":unique,"received":unique+batch.duplicates+batch.skipped,
            "cancellable":true}),
        )
    }
}

fn state(s: ImportState) -> &'static str {
    match s {
        ImportState::Wanted => "wanted",
        ImportState::Active => "active",
        ImportState::Completed => "completed",
    }
}

struct Preview {
    frozen: Frozen,
    token: String,
    expires: Instant,
    revision: Option<String>,
    partial: bool,
    warnings: Vec<String>,
    skipped: usize,
    duplicates: usize,
    seq: u64,
}

fn prepare(
    library: &Library,
    fetch: &mut Fetch,
    batch: Batch,
    revision: Option<String>,
) -> Result<(Preview, Value)> {
    let n = batch.works.len();
    fetch.progress("planning", n, Some(n), &batch)?;
    let source = fetch.job.source;
    let (library_id, expected) = library.export_sync_with_id().map_err(|e| e.to_string())?;
    let at = now_ms()?;
    let snapshots = batch.works.iter().map(Work::snapshot).collect::<Vec<_>>();
    let records = batch
        .works
        .iter()
        .zip(&snapshots)
        .map(|(w, s)| w.record(source, s, at))
        .collect::<Vec<_>>();
    let plan = plan_batch_import(&expected, &records);
    let mut rows = Vec::new();
    let mut counts = json!({"added":0,"updated":0,"unchanged":0,"conflicts":0,"skipped":batch.skipped,"duplicates":batch.duplicates});
    for (row, work) in plan
        .rows()
        .map_err(|_| "导入资料或进度无效")?
        .iter()
        .zip(&batch.works)
    {
        let (result, count, change) = match row.result {
            ImportResult::Added => ("added", "added", "新增收藏"),
            ImportResult::Updated if row.default_decision == ImportDecision::Advance => {
                ("updated", "updated", "推进阅读进度")
            }
            ImportResult::Updated => ("updated", "updated", "补全资料"),
            ImportResult::Identical => ("unchanged", "unchanged", ""),
            ImportResult::Conflict => ("conflict", "conflicts", ""),
            ImportResult::Duplicate => ("skipped", "duplicates", ""),
        };
        counts[count] = (counts[count].as_u64().unwrap() + 1).into();
        rows.push(json!({"rowId":row.id,"sourceRef":format!("{source}:{}:{}",work.category,work.id),
            "category":work.category,"title":work.title,"subtitle":(!work.subtitle.is_empty()).then_some(&work.subtitle),
            "before":row.before.map(state),"after":state(row.after),"beforePercent":row.before_percent,"afterPercent":row.after_percent,
            "markedOn":work.marked_on,"changes":(!change.is_empty()).then_some(change).as_slice(),"reasons":row.reason.as_slice(),
            "result":result,"allowed":row.allowed,"defaultDecision":row.default_decision}));
    }
    let token = uuid::Uuid::new_v4().to_string();
    let response = json!({"jobId":fetch.job.id,"source":source,"token":token,"partial":batch.partial,
        "counts":counts,"rows":rows,"warnings":batch.warnings,"expiresAtMs":now_ms()?+TTL.as_millis() as i64});
    let pending = Preview {
        frozen: Frozen {
            library_id,
            expected,
            plan,
            at,
        },
        token,
        expires: Instant::now() + TTL,
        revision,
        partial: batch.partial,
        warnings: batch.warnings,
        skipped: batch.skipped,
        duplicates: batch.duplicates,
        seq: fetch.seq + 1,
    };
    Ok((pending, response))
}

enum Stage {
    Fetching,
    Ready(Box<Preview>),
    Committing,
}

#[derive(Default)]
pub(crate) struct ExternalImportPending(Mutex<Option<(Job, Stage)>>);

impl ExternalImportPending {
    fn change_key(
        &self,
        operation: impl FnOnce() -> std::result::Result<SecretStatus, SecretError>,
    ) -> Result<KeyStatus> {
        let mut active = self.0.lock().map_err(|_| "导入状态不可用")?;
        let status = operation().map_err(secret_error)?;
        if let Some((job, stage)) = active.as_ref()
            && job.source == "weread"
        {
            match stage {
                Stage::Fetching => job.cancelled.store(true, Ordering::Release),
                Stage::Ready(_) => *active = None,
                Stage::Committing => {}
            }
        }
        Ok(KeyStatus { status })
    }

    fn cancel(&self, window: &str, id: &str) -> Result<&'static str> {
        let mut active = self.0.lock().map_err(|_| "导入状态不可用")?;
        let Some((job, stage)) = active
            .as_ref()
            .filter(|(j, _)| j.window == window && j.id == id)
        else {
            return Ok("idle");
        };
        Ok(match stage {
            Stage::Fetching => {
                job.cancelled.store(true, Ordering::Release);
                "stopping"
            }
            Stage::Ready(_) => {
                *active = None;
                "cancelled"
            }
            Stage::Committing => "committing",
        })
    }

    fn preview(
        &self,
        window: &str,
        id: String,
        request: Request,
        library: &Library,
        send: &mut dyn FnMut(Remote<'_>) -> Result<Vec<u8>>,
        emit: &dyn Fn(Value) -> Result<()>,
        interval: Duration,
    ) -> Result<Value> {
        if id.trim().is_empty() || id.len() > 128 {
            return Err("任务标识无效".into());
        }
        let source = match request {
            Request::Weread { .. } => "weread",
            Request::Douban { .. } => "douban",
        };
        let job = Job {
            window: window.into(),
            id,
            source,
            cancelled: Arc::default(),
        };
        {
            let mut active = self.0.lock().map_err(|_| "导入状态不可用")?;
            if let Some((prior, stage)) = active.as_ref()
                && !matches!(stage,Stage::Ready(p) if prior.window==window || p.expires<=Instant::now())
            {
                return Err("已有导入任务，请稍后再试".into());
            }
            *active = Some((job.clone(), Stage::Fetching));
        }
        let mut fetch = Fetch {
            job: &job,
            send,
            emit,
            interval,
            next: Instant::now(),
            seq: 0,
        };
        let result = (|| {
            let (batch, revision) = match request {
                Request::Weread { include_private } => {
                    let (key, revision) = secret_store::read_weread_key()
                        .map_err(secret_error)?
                        .ok_or("请先配置微信读书密钥")?;
                    (
                        weread::fetch(&mut fetch, &key, include_private)?,
                        Some(revision),
                    )
                }
                Request::Douban {
                    user_id,
                    scopes,
                    include_feed,
                } => (
                    douban::fetch(&mut fetch, &user_id, scopes, include_feed)?,
                    None,
                ),
            };
            prepare(library, &mut fetch, batch, revision)
        })();
        let mut active = self.0.lock().map_err(|_| "导入状态不可用")?;
        *active = None;
        match job.check().and(result) {
            Ok((preview, response)) => {
                let count = response["rows"].as_array().unwrap().len();
                emit(
                    json!({"jobId":job.id,"source":source,"seq":preview.seq,"phase":"ready","done":count,"total":count,
                    "received":count+preview.duplicates+preview.skipped,"unique":count,"cancellable":true}),
                )?;
                *active = Some((job.clone(), Stage::Ready(Box::new(preview))));
                Ok(response)
            }
            Err(error) => {
                emit(
                    json!({"jobId":job.id,"source":source,"seq":fetch.seq+1,"phase":if error==CANCELLED{"cancelled"}else{"failed"},
                    "done":0,"total":null,"received":0,"unique":0,"cancellable":false}),
                )?;
                Err(error)
            }
        }
    }

    fn confirm(
        &self,
        window: &str,
        token: &str,
        accept_partial: bool,
        selections: Vec<Selection>,
        library: &Library,
        settings: &SettingsFile,
        emit: &dyn Fn(Value) -> Result<()>,
    ) -> Result<Value> {
        let mut active = self.0.lock().map_err(|_| "导入状态不可用")?;
        let Some((job, Stage::Ready(p))) = active.as_ref() else {
            return Err(EXPIRED.into());
        };
        if job.window != window || p.token != token {
            return Err(EXPIRED.into());
        }
        if p.expires <= Instant::now()
            || (p.revision.is_some()
                && p.revision
                    != secret_store::read_weread_key()
                        .map_err(secret_error)?
                        .map(|(_, r)| r))
        {
            *active = None;
            return Err(EXPIRED.into());
        }
        if p.partial && !accept_partial {
            return Err("请先确认只合并已拉取的部分记录".into());
        }
        let rows = p.frozen.plan.rows().map_err(|_| EXPIRED)?;
        let mut choices = BTreeMap::new();
        for s in selections {
            if choices.insert(s.row_id, s.decision).is_some() {
                return Err("导入选择重复".into());
            }
        }
        let (mut added, mut updated, mut unchanged, mut skipped) = (0, 0, 0, p.skipped);
        for row in rows {
            let choice = *choices.get(&row.id).unwrap_or(&row.default_decision);
            if !row.allowed.contains(&choice) {
                return Err("导入选择无效".into());
            }
            match choice {
                ImportDecision::Apply => added += 1,
                ImportDecision::Skip if row.result == ImportResult::Identical => unchanged += 1,
                ImportDecision::Skip => skipped += 1,
                _ => updated += 1,
            }
        }
        let count = rows.len();
        if choices.keys().any(|id| {
            !id.parse::<usize>()
                .ok()
                .and_then(|i| rows.get(i))
                .is_some_and(|row| row.id == *id)
        }) {
            return Err("导入选择包含未知行".into());
        }
        let job = job.clone();
        let Some((_, Stage::Ready(p))) = active.replace((job.clone(), Stage::Committing)) else {
            unreachable!()
        };
        drop(active);
        let progress = |phase: &str, seq: u64| {
            emit(
                json!({"jobId":job.id,"source":job.source,"phase":phase,"seq":seq,
            "done":count,"total":count,"unique":count,"received":count+p.skipped+p.duplicates,"cancellable":false}),
            )
        };
        let result = progress("committing", p.seq + 1)
            .and_then(|_| p.frozen.apply(library, settings, &choices));
        *self.0.lock().map_err(|_| "导入状态不可用")? = None;
        let mut warnings = p.warnings;
        if progress(if result.is_ok() { "done" } else { "failed" }, p.seq + 2).is_err() {
            warnings.push("无法通知窗口导入结果".into());
        }
        let outcome = match result? {
            ApplyOutcome::Complete => "complete",
            ApplyOutcome::NeedsRecovery => "needs-recovery",
        };
        Ok(
            json!({"jobId":job.id,"outcome":outcome,"partial":p.partial,"added":added,"updated":updated,
            "unchanged":unchanged,"skipped":skipped,"duplicates":p.duplicates,"warnings":warnings}),
        )
    }
}

#[tauri::command]
pub(crate) fn cancel_external_import<R: tauri::Runtime>(
    window: WebviewWindow<R>,
    pending: State<ExternalImportPending>,
    job_id: String,
) -> Result<Value> {
    Ok(json!({"status":pending.cancel(window.label(),&job_id)?}))
}

#[tauri::command]
pub(crate) async fn preview_external_import<R: tauri::Runtime>(
    window: WebviewWindow<R>,
    job_id: String,
    request: Request,
) -> Result<Value> {
    tauri::async_runtime::spawn_blocking(move || {
        let client = Remote::client()?;
        let interval = Duration::from_secs(if matches!(request, Request::Weread { .. }) {
            1
        } else {
            5
        });
        window.state::<ExternalImportPending>().preview(
            window.label(),
            job_id,
            request,
            &window.state::<Library>(),
            &mut |remote| {
                let prefs = crate::settings::read_settings(window.state::<SettingsFile>())
                    .map_err(|_| "读取来源设置失败")?;
                remote.check_enabled(&prefs)?;
                remote.send(&client)
            },
            &|value| {
                window
                    .emit_to(window.label(), EVENT, value)
                    .map_err(|_| "导入窗口不可用".into())
            },
            interval,
        )
    })
    .await
    .map_err(|_| "导入任务异常结束")?
}

#[tauri::command(async)]
pub(crate) fn confirm_external_import<R: tauri::Runtime>(
    window: WebviewWindow<R>,
    pending: State<ExternalImportPending>,
    library: State<Library>,
    settings: State<SettingsFile>,
    token: String,
    accept_partial: bool,
    selections: Vec<Selection>,
) -> Result<Value> {
    pending.confirm(
        window.label(),
        &token,
        accept_partial,
        selections,
        &library,
        &settings,
        &|value| {
            window
                .emit_to(window.label(), EVENT, value)
                .map_err(|_| "导入窗口不可用".into())
        },
    )
}
