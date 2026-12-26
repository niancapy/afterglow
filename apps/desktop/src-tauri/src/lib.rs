use afterglow_store::{ManualState, ProgressChoice, json::Library};
use rusqlite::Connection;
use tauri::State;
mod backup;
mod csv_io;
mod external_sync;
mod sources;
mod statistics;
mod settings;
mod secret_store;
#[cfg(windows)]
mod sync;
mod update;

#[cfg(target_os = "android")]
use tauri::tao::platform::android::prelude::{JNIEnv, JniResult, JObject};

#[cfg(target_os = "android")]
fn android_bridge<T>(
    call: impl FnOnce(&mut JNIEnv, &JObject) -> JniResult<T>,
) -> Result<T, ()> {
    use tauri::tao::platform::android::prelude::{JClass, jni::JavaVM, main_android_context};

    let context = main_android_context().ok_or(())?;
    // Tao 持有进程 VM 和 Activity 全局引用，局部对象限于当前线程的 JNI 帧。
    let vm = unsafe { JavaVM::from_raw(context.java_vm.cast()) }.map_err(|_| ())?;
    let mut env = vm.attach_current_thread().map_err(|_| ())?;
    let activity = unsafe { JObject::from_raw(context.context_jobject.cast()) };
    let result = env.with_local_frame(16, |env| -> JniResult<_> {
        let name = env.new_string("com.niancapy.afterglow.AfterglowBridge")?;
        let class = env.call_method(
            &activity, "getAppClass", "(Ljava/lang/String;)Ljava/lang/Class;", &[(&name).into()],
        )?.l()?;
        let bridge = env.new_object(
            JClass::from(class), "(Landroid/content/Context;)V", &[(&activity).into()],
        )?;
        call(env, &bridge)
    });
    if result.is_err() {
        env.exception_clear().map_err(|_| ())?;
    }
    result.map_err(|_| ())
}

#[cfg(windows)]
fn user_path(value: &str) -> Result<std::path::PathBuf, String> {
    let path = std::path::Path::new(value);
    let Ok(relative) = path.strip_prefix("~") else {
        return Ok(path.to_owned());
    };
    let home = dirs::home_dir().ok_or("无法定位用户主目录")?;
    Ok(home.join(relative))
}

#[cfg(windows)]
#[test]
fn paths_expand_only_a_leading_home_component() {
    let home = dirs::home_dir().unwrap();
    assert_eq!(user_path("~/备份/完整").unwrap(), home.join("备份").join("完整"));
    assert_eq!(user_path("~").unwrap(), home);
    assert_eq!(user_path("~other/备份").unwrap(), std::path::Path::new("~other/备份"));
    assert_eq!(user_path(home.to_str().unwrap()).unwrap(), home);
}

fn edit_work<T>(library: &Library, work_id: i64, revision: &str, round_id: Option<i64>,
    action: impl FnOnce(&mut Connection) -> afterglow_store::Result<T>) -> Result<T, String> {
    library.write(Some((work_id, revision)), |db| {
        if let Some(round) = round_id {
            let belongs: bool = db.query_row("SELECT EXISTS(SELECT 1 FROM rounds WHERE work_id=?1 AND round_id=?2)", [work_id,round], |row| row.get(0))?;
            if !belongs { return Err("此轮不属于当前作品，请重新载入".into()); }
        }
        Ok((work_id, action(db)?))
    }).map_err(|error| error.to_string())
}

#[tauri::command(async)]
fn collect(library: State<Library>, request_id: &str, category: &str, title: &str, state: ManualState<'_>) -> Result<i64, String> {
    library.write(None, |db| {
        let id = afterglow_store::collect_manual(db, request_id, category, title, state)?;
        Ok((id, id))
    }).map_err(|error| error.to_string())
}

#[tauri::command(async)]
fn add_note(library: State<Library>, work_id: i64, revision: &str, event_id: &str, text: &str) -> Result<Option<i64>, String> {
    edit_work(&library, work_id, revision, None, |db| afterglow_store::add_note(db, work_id, event_id, text))
}

#[tauri::command(async)]
fn start_round(library: State<Library>, work_id: i64, revision: &str, previous: Option<i64>, event_id: &str) -> Result<i64, String> {
    edit_work(&library, work_id, revision, previous, |db| afterglow_store::start_round(db, work_id, previous, event_id))
}

#[tauri::command(async)]
fn set_initial_goal(library: State<Library>, work_id: i64, revision: &str, round_id: i64, unit: &str, target: Option<&str>) -> Result<(), String> {
    edit_work(&library, work_id, revision, Some(round_id), |db| afterglow_store::set_initial_goal(db, round_id, unit, target))
}

#[tauri::command(async)]
fn record_progress(library: State<Library>, work_id: i64, revision: &str, round_id: i64, event_id: &str, position: &str) -> Result<(), String> {
    edit_work(&library, work_id, revision, Some(round_id), |db| afterglow_store::record_progress(db, round_id, event_id, position))
}

#[tauri::command(async)]
fn save_game_record(library: State<Library>, work_id: i64, revision: &str, event_id: &str, change: afterglow_store::game::GameChange) -> Result<(), String> {
    edit_work(&library, work_id, revision, None, |db| afterglow_store::game::save(db, work_id, event_id, change))
}

#[tauri::command(async)]
fn change_progress(library: State<Library>, work_id: i64, revision: &str, round_id: i64, choice: ProgressChoice<'_>) -> Result<i64, String> {
    edit_work(&library, work_id, revision, Some(round_id), |db| afterglow_store::change_progress(db, round_id, choice))
}

#[tauri::command(async)]
fn shelf_action(library: State<Library>, work_id:i64, revision:&str, previous:Option<i64>, event_id:&str, action:afterglow_store::lifecycle::Action<'_>) -> Result<(), String> {
    edit_work(&library, work_id, revision, previous, |db| afterglow_store::lifecycle::act(db,work_id,previous,event_id,action))
}

#[tauri::command(async)]
fn delete_work(library: State<Library>, work_id: i64, revision: &str, identity: &str) -> Result<(), String> {
    edit_work(&library, work_id, revision, None, |db| remove_entry(db, work_id, identity))
}

fn remove_entry(db: &mut Connection, work_id: i64, identity: &str) -> afterglow_store::Result<()> {
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let matches: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM works WHERE work_id=?1 AND
        json_array(creation_request_id,source_id,category,external_id,created_at_ms)=?2)", rusqlite::params![work_id,identity], |row| row.get(0))?;
    if !matches { return Err("条目已改变，请重新打开收藏后确认删除".into()); }
    tx.execute("DELETE FROM events WHERE work_id=?1", [work_id])?;
    tx.execute("DELETE FROM rounds WHERE work_id=?1", [work_id])?;
    tx.execute("DELETE FROM assets WHERE work_id=?1", [work_id])?;
    tx.execute("DELETE FROM works WHERE work_id=?1", [work_id])?;
    tx.commit()?;
    Ok(())
}

#[derive(serde::Serialize)]
struct CompletedPass {
    round_id: i64,
    pass_number: i64,
    day: Option<String>,
    unit: Option<String>,
}

#[derive(serde::Serialize)]
struct LibraryRow {
    work_id: i64,
    identity: Option<String>,
    category: String,
    title: String,
    outcome: String,
    archived: bool,
    completions: Vec<CompletedPass>,
    round_id: Option<i64>,
    mode: Option<String>,
    active: bool,
    unit: Option<String>,
    target_scaled: Option<String>,
    position_scaled: String,
    latest_note: Option<String>,
    latest_note_at_ms: Option<i64>,
    latest_activity_at_ms: Option<i64>,
    round_order: Option<i64>,
    pass_number: Option<i64>,
    facts: Vec<sources::Fact>,
    cover_key: Option<String>,
    version_hint: Option<String>,
    source_id: Option<String>,
    source_name: Option<String>,
    external_id: Option<String>,
    summary: Option<String>,
}

fn library_rows(db: &Connection, work_id: Option<i64>) -> rusqlite::Result<Vec<LibraryRow>> {
    let snapshot = db.unchecked_transaction()?;
    let rows = library_snapshot(&snapshot, work_id)?;
    snapshot.commit()?;
    Ok(rows)
}

fn library_snapshot(db: &Connection, work_id: Option<i64>) -> rusqlite::Result<Vec<LibraryRow>> {
    let mut query = db.prepare("SELECT w.work_id,w.category,w.title,
        COALESCE(r.outcome,'wanted'),
        r.round_id,r.progress_mode,w.archived_at_ms IS NULL AND r.outcome IS 'open' AND
        (SELECT kind FROM events WHERE work_id=w.work_id AND round_id=r.round_id AND kind IN ('start','restart','archive','resume') ORDER BY event_order DESC LIMIT 1) IS NOT 'archive',
        note.note_text,
        r.unit_label,CAST(r.target_scaled AS TEXT),CAST(COALESCE((SELECT position_scaled FROM events WHERE work_id=w.work_id AND round_id=r.round_id AND kind='progress' ORDER BY event_order DESC LIMIT 1),0) AS TEXT)
        ,(SELECT asset_key FROM assets WHERE work_id=w.work_id AND asset_key='cover'),
        json_extract(w.source_snapshot_json,'$.version_hint'),w.source_id,w.external_id,
        CASE WHEN ?1 IS NOT NULL THEN json_extract(w.source_snapshot_json,'$.summary') END,
        r.round_order, CASE WHEN r.round_id IS NOT NULL THEN
            1+(SELECT COUNT(*) FROM rounds WHERE work_id=w.work_id AND outcome='completed' AND round_order<r.round_order) END,
        note.occurred_at_ms, CASE WHEN ?1 IS NOT NULL THEN json_extract(w.source_snapshot_json,'$.facts') END,w.archived_at_ms IS NOT NULL AND r.outcome IS NOT 'completed'
        ,CASE WHEN ?1 IS NOT NULL THEN json_array(w.creation_request_id,w.source_id,w.category,w.external_id,w.created_at_ms) END,w.source_name,w.manual_details_json
        ,(SELECT MAX(submitted_at_ms) FROM events WHERE work_id=w.work_id)
        FROM works w LEFT JOIN rounds r ON r.round_id=(SELECT round_id FROM rounds WHERE work_id=w.work_id ORDER BY round_order DESC LIMIT 1)
        LEFT JOIN events note ON note.event_id=
            (SELECT event_id FROM events WHERE work_id=w.work_id AND kind='note' ORDER BY event_order DESC LIMIT 1)
        WHERE ?1 IS NULL OR w.work_id=?1 ORDER BY w.created_at_ms DESC,w.work_id DESC")?;
    let mut rows = query.query_map([work_id], |row| {
        let mut entry = LibraryRow {
            work_id: row.get(0)?, category: row.get(1)?, title: row.get(2)?, outcome: row.get(3)?,
            round_id: row.get(4)?, mode: row.get(5)?, active: row.get(6)?, latest_note: row.get(7)?,
            unit: row.get(8)?, target_scaled: row.get(9)?, position_scaled: row.get(10)?,
            cover_key: row.get(11)?, version_hint: row.get(12)?, source_id: row.get(13)?, external_id: row.get(14)?,
            summary: row.get(15)?, round_order: row.get(16)?, pass_number: row.get(17)?, latest_note_at_ms: row.get(18)?,
            archived: row.get(20)?, identity: row.get(21)?, source_name: row.get(22)?, completions: Vec::new(),
            latest_activity_at_ms: row.get(24)?,
            facts: match row.get::<_,Option<String>>(19)? {
                Some(json) => serde_json::from_str(&json).map_err(|error| rusqlite::Error::FromSqlConversionFailure(19,rusqlite::types::Type::Text,Box::new(error)))?,
                None => Vec::new(),
            },
        };
        if let Some(details) = row.get::<_,Option<String>>(23)? {
            let invalid = |error| rusqlite::Error::FromSqlConversionFailure(23, rusqlite::types::Type::Text, Box::new(error));
            let value = serde_json::from_str(&details).map_err(invalid)?;
            if let Some(info) = afterglow_store::import::project_eryou(&entry.category, &value) {
                entry.version_hint = info.version_hint;
                entry.summary = info.summary;
                entry.facts = serde_json::from_value(serde_json::json!(info.facts)).map_err(invalid)?;
            }
        }
        Ok(entry)
    })?.collect::<rusqlite::Result<Vec<_>>>()?;
    let mut by_work: std::collections::HashMap<_,_> = rows.iter_mut().map(|row| (row.work_id, &mut row.completions)).collect();
    let mut history = db.prepare("SELECT r.work_id,r.round_id,ROW_NUMBER() OVER (PARTITION BY r.work_id ORDER BY r.round_order),
        COALESCE(e.occurred_on,date(e.occurred_at_ms/1000.0,'unixepoch','+8 hours')),r.unit_label
        FROM rounds r JOIN events e ON e.round_id=r.round_id AND e.completion_kind IS NOT NULL
        WHERE r.outcome='completed' AND (?1 IS NULL OR r.work_id=?1)")?;
    let mut entries = history.query([work_id])?;
    while let Some(entry) = entries.next()? {
        if let Some(passes) = by_work.get_mut(&entry.get::<_,i64>(0)?) {
            passes.push(CompletedPass {round_id:entry.get(1)?,pass_number:entry.get(2)?,day:entry.get(3)?,unit:entry.get(4)?});
        }
    }
    Ok(rows)
}

#[derive(serde::Serialize)]
struct ShelfSnapshot {
    rows: Vec<LibraryRow>,
    issues: Vec<String>,
}

#[tauri::command(async)]
fn list_library(library: State<Library>) -> Result<ShelfSnapshot, String> {
    let snapshot = library.catalog().map_err(|error| error.to_string())?;
    let rows = library_rows(&snapshot.db, None).map_err(|error| error.to_string())?;
    Ok(ShelfSnapshot { rows, issues: snapshot.issues })
}

#[derive(serde::Serialize)]
struct WorkDetail {
    #[serde(flatten)] row: LibraryRow,
    revision: String,
    game: Option<afterglow_store::game::GameRecord>,
}

#[cfg(windows)]
#[tauri::command]
async fn restore_collection(library: State<'_, Library>, source: String) -> Result<usize, String> {
    let library = library.inner().clone();
    let source = user_path(&source)?;
    tauri::async_runtime::spawn_blocking(move || library.restore_empty(&source).map_err(|error| error.to_string()))
        .await.map_err(|_| "恢复收藏中断".to_owned())?
}

#[tauri::command(async)]
fn get_work(library: State<Library>, work_id: i64) -> Result<WorkDetail, String> {
    let snapshot = library.work_snapshot(work_id).map_err(|error| error.to_string())?;
    let revision = snapshot.revision(work_id).ok_or_else(|| snapshot.issues.first().map(String::as_str).unwrap_or("收藏不存在"))?.to_owned();
    work_detail(&snapshot.db, work_id, revision).map_err(|error| error.to_string())
}

fn work_detail(db: &Connection, work_id: i64, revision: String) -> afterglow_store::Result<WorkDetail> {
    let row = library_rows(db, Some(work_id))?.pop().ok_or("收藏不存在")?;
    let game = if row.category == "game" { Some(afterglow_store::game::read(db, work_id)?) } else { None };
    Ok(WorkDetail { row, revision, game })
}

#[derive(serde::Serialize)]
struct TimelineEvent {
    game_description: Option<String>,
    event_id: String,
    kind: String,
    occurred_at_ms: Option<i64>,
    occurred_on: Option<String>,
    position_scaled: Option<String>,
    note_text: Option<String>,
    completion_kind: Option<String>,
    previous_scaled: Option<String>,
    elapsed_days: Option<i64>,
    #[serde(skip)] event_order: i64,
}

#[derive(serde::Serialize)]
struct TimelinePage {
    events: Vec<TimelineEvent>,
    next_before: Option<i64>,
}

fn timeline_page(db: &Connection, work_id: i64, round_id: i64, before: Option<i64>) -> rusqlite::Result<TimelinePage> {
    const PAGE_SIZE: usize = 30;
    let mut query = db.prepare("SELECT e.event_id,e.kind,e.occurred_at_ms,e.occurred_on,CAST(e.position_scaled AS TEXT),e.note_text,e.completion_kind,e.event_order,
        CASE WHEN e.kind='progress' THEN CAST(COALESCE((SELECT p.position_scaled FROM events p WHERE p.work_id=e.work_id
          AND p.round_id=e.round_id AND p.kind='progress' AND p.event_order<e.event_order ORDER BY p.event_order DESC LIMIT 1),0) AS TEXT) END,
        CASE WHEN e.completion_kind IS NOT NULL THEN 1 + CAST(julianday(COALESCE(e.occurred_on,date(e.occurred_at_ms/1000.0,'unixepoch','+8 hours')))
          - julianday(COALESCE(s.occurred_on,date(s.occurred_at_ms/1000.0,'unixepoch','+8 hours'))) AS INTEGER) END
        ,g.cleared,g.all_achievements,g.unlocked,g.total
        FROM events e LEFT JOIN events s ON s.round_id=e.round_id AND s.kind IN ('start','restart')
        LEFT JOIN game_events g ON g.work_id=e.work_id AND g.request_id=e.event_id AND e.kind='game'
        WHERE e.work_id=?1 AND e.round_id=?2 AND e.event_order<=COALESCE(?3-1,9223372036854775807)
        ORDER BY e.event_order DESC LIMIT ?4")?;
    let mut events: Vec<_> = query.query_map(rusqlite::params![work_id,round_id,before,PAGE_SIZE as i64+1], |row| Ok(TimelineEvent {
        event_id: row.get(0)?, kind: row.get(1)?, occurred_at_ms: row.get(2)?, occurred_on: row.get(3)?,
        position_scaled: row.get(4)?, note_text: row.get(5)?, completion_kind: row.get(6)?, event_order: row.get(7)?,
        previous_scaled: row.get(8)?, elapsed_days: row.get(9)?,
        game_description: match row.get::<_,Option<bool>>(10)? {
            Some(cleared) => Some(afterglow_store::game::description(cleared,row.get(11)?,row.get(12)?,row.get(13)?)),
            None => None,
        },
    }))?.collect::<rusqlite::Result<_>>()?;
    let next_before = (events.len() > PAGE_SIZE).then(|| events[PAGE_SIZE-1].event_order);
    events.truncate(PAGE_SIZE);
    Ok(TimelinePage { events, next_before })
}

#[tauri::command(async)]
fn get_round_timeline(library: State<Library>, work_id: i64, round_id: i64, before: Option<i64>) -> Result<TimelinePage,String> {
    let snapshot = library.work_snapshot(work_id).map_err(|error| error.to_string())?;
    timeline_page(&snapshot.db,work_id,round_id,before).map_err(|error| error.to_string())
}

#[cfg(test)]
fn sqlite_version() -> Result<String, String> {
    rusqlite::Connection::open_in_memory()
        .and_then(|database| database.query_row("SELECT sqlite_version()", [], |row| row.get(0)))
        .map_err(|error| error.to_string())
}

#[cfg(target_os = "android")]
#[tauri::mobile_entry_point]
pub fn start() {
    run().expect("启动余韵");
}

pub fn run() -> std::io::Result<()> {
    let context = tauri::generate_context!();
    let builder = tauri::Builder::default();
    #[cfg(windows)]
    let builder = {
        let settings = settings::SettingsFile::for_app(context.config())?;
        if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--initialize-settings")) {
            return settings.initialize();
        }
        builder.manage(settings.library()).manage(settings).manage(sync::Runtime::default())
    };
    #[cfg(target_os = "android")]
    let builder = builder.setup(|app| {
        use tauri::Manager;
        let settings = settings::SettingsFile::for_android(app.path().app_data_dir()?);
        app.manage(settings.library());
        app.manage(settings);
        Ok(())
    });
    let builder = builder
        .plugin(tauri_plugin_fs::init())
        .plugin(tauri_plugin_dialog::init())
        .manage(update::UpdateRuntime::default());
    builder
        .manage(backup::Pending::default())
        .manage(csv_io::CsvPending::default())
        .manage(external_sync::ExternalImportPending::default())
        .manage(sources::Sources::default())
        .invoke_handler(tauri::generate_handler![collect, add_note, start_round, set_initial_goal, record_progress, save_game_record, change_progress, shelf_action, delete_work, list_library, get_work, get_round_timeline,
            sources::list_sources, sources::list_store_packages, sources::search_page, sources::get_source_detail, sources::collect_source, sources::read_source_cover, sources::refresh_weread, sources::refresh_qidian,
            #[cfg(windows)] restore_collection,
            update::check_app_update,
            #[cfg(target_os = "android")] update::open_android_update,
            #[cfg(windows)] update::download_app_update,
            #[cfg(windows)] update::cancel_app_update_download,
            #[cfg(windows)] update::install_app_update,
            backup::export_backup, backup::preview_backup, backup::resolve_backup,
            csv_io::preview_csv, csv_io::resolve_csv, csv_io::export_csv,
            external_sync::weread_key_status, external_sync::save_weread_key, external_sync::clear_weread_key,
            external_sync::preview_external_import, external_sync::confirm_external_import, external_sync::cancel_external_import,
            #[cfg(windows)] sources::twitch::plugin_credential_status,
            #[cfg(windows)] sources::twitch::save_plugin_credentials,
            #[cfg(windows)] sources::twitch::clear_plugin_credentials,
            #[cfg(windows)] sync::get_sync_settings,
            #[cfg(windows)] sync::save_sync_settings,
            #[cfg(windows)] sync::test_sync_connection,
            #[cfg(windows)] sync::get_sync_status,
            #[cfg(windows)] sync::get_sync_size,
            #[cfg(windows)] sync::run_sync,
            #[cfg(windows)] sync::resolve_sync,
            statistics::get_statistics, settings::read_settings, settings::save_settings, settings::read_local_cover])
        .run(context)
        .expect("启动 Afterglow");
    Ok(())
}

#[test]
fn game_detail_and_history_share_the_saved_round() {
    let mut db = afterglow_store::open(std::path::Path::new(":memory:")).unwrap();
    let work = afterglow_store::collect_manual_wanted(&mut db,"game","game","游戏").unwrap();
    let round = afterglow_store::start_round(&mut db,work,None,"start").unwrap();
    let change = serde_json::from_value(serde_json::json!({"add_hours":"2.5", "platforms":["PC"],"round":{
        "round_id":round,"enabled":true,"unlocked":40,"total":40,"cleared":false,"perfected":false,"confirm_fill":false
    }})).unwrap();
    afterglow_store::game::save(&mut db,work,"last",change).unwrap();
    let detail = serde_json::to_value(work_detail(&db,work,"revision".into()).unwrap()).unwrap();
    assert_eq!(detail["game"]["hours_scaled"],"25");
    assert_eq!(detail["game"]["rounds"][round.to_string()]["perfected"],true);
    let page = timeline_page(&db,work,round,None).unwrap();
    assert_eq!(page.events.len(),2);
    assert!(page.events[0].game_description.as_deref().unwrap().contains("全成就"));
    assert_eq!(detail["outcome"],"open");
}

#[test]
fn reads_bundled_sqlite_version() {
    assert_eq!(sqlite_version().unwrap(), "3.54.1");
}

#[test]
fn library_summary_reads_saved_status_after_reopen() {
    use afterglow_store::{EventTime, ManualState, collect_manual, open};
    let path = std::env::temp_dir().join(format!("afterglow-host-{}.sqlite", std::process::id()));
    let mut db = open(&path).unwrap();
    collect_manual(&mut db, "work", "book", "测试", ManualState::Completed {
        start: EventTime::Unknown, finish: EventTime::Date("2025-01-02")
    }).unwrap();
    drop(db);
    let rows = library_rows(&open(&path).unwrap(), None).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!((rows[0].title.as_str(), rows[0].outcome.as_str()), ("测试", "completed"));
    std::fs::remove_file(path).unwrap();
}

#[test]
fn latest_activity_uses_submission_times_across_events_per_work() {
    use afterglow_store::{add_note, collect_manual_wanted, open, record_progress, set_initial_goal, start_round};
    let mut db = open(std::path::Path::new(":memory:")).unwrap();
    let work = collect_manual_wanted(&mut db, "w", "book", "九章").unwrap();
    let other = collect_manual_wanted(&mut db, "other", "book", "新作").unwrap();
    let round = start_round(&mut db, work, None, "s").unwrap();
    set_initial_goal(&mut db, round, "章", Some("9")).unwrap();
    add_note(&mut db, work, "note", "感想").unwrap();
    record_progress(&mut db, round, "p", "3").unwrap();
    db.execute("UPDATE events SET submitted_at_ms=CASE event_id WHEN 'p' THEN 300 WHEN 'note' THEN 200 ELSE 100 END", []).unwrap();
    let rows = library_rows(&db, None).unwrap();
    let activity = |id| rows.iter().find(|row| row.work_id == id).unwrap().latest_activity_at_ms;
    assert_eq!(activity(work), Some(300));
    assert_eq!(activity(other), None);
}

#[test]
fn library_summary_shows_the_saved_goal_and_position() {
    use afterglow_store::{collect_manual_wanted, open, record_progress, set_initial_goal, start_round};
    let mut db = open(std::path::Path::new(":memory:")).unwrap();
    let work = collect_manual_wanted(&mut db, "w", "book", "九章").unwrap();
    let round = start_round(&mut db, work, None, "s").unwrap();
    set_initial_goal(&mut db, round, "章", Some("9")).unwrap();
    record_progress(&mut db, round, "p", "3").unwrap();
    let row = library_rows(&db, Some(work)).unwrap().pop().unwrap();
    assert!(row.active);
    assert_eq!((row.unit.as_deref(), row.position_scaled.as_str(), row.target_scaled.as_deref()), (Some("章"), "30", Some("90")));
    record_progress(&mut db, round, "end", "9").unwrap();
    let row = library_rows(&db, Some(work)).unwrap().pop().unwrap();
    assert!(!row.active);
    assert_eq!(row.outcome, "completed");
}

#[test]
fn detail_counts_completed_passes_and_dates_the_same_note() {
    use afterglow_store::{EventTime, add_note, change_progress, collect_manual, record_progress, set_initial_goal, start_round};
    let mut db = afterglow_store::open(std::path::Path::new(":memory:")).unwrap();
    let work = collect_manual(&mut db,"w","book","旧作",ManualState::Completed{start:EventTime::Unknown,finish:EventTime::Date("2025-01-01")}).unwrap();
    let first = library_rows(&db,Some(work)).unwrap()[0].round_id.unwrap();
    let second = start_round(&mut db,work,Some(first),"start2").unwrap();
    set_initial_goal(&mut db,second,"章",None).unwrap();
    record_progress(&mut db,second,"step","1").unwrap();
    change_progress(&mut db,second,ProgressChoice::Disable).unwrap();
    change_progress(&mut db,second,ProgressChoice::Restart("restart")).unwrap();
    add_note(&mut db,work,"older","先前感想").unwrap();
    add_note(&mut db,work,"note","最新感想").unwrap();
    db.execute("UPDATE events SET occurred_at_ms=123456 WHERE event_id='note'",[]).unwrap();
    let row = serde_json::to_value(library_rows(&db,Some(work)).unwrap().pop().unwrap()).unwrap();
    assert_eq!(row["round_order"],3);
    assert_eq!(row["pass_number"],2);
    assert_eq!(row["latest_note"],"最新感想");
    assert_eq!(row["latest_note_at_ms"],123456);
    let shelf = library_rows(&db, None).unwrap().pop().unwrap();
    assert_eq!(shelf.latest_note.as_deref(), Some("最新感想"));
    assert_eq!(shelf.latest_note_at_ms, Some(123456));
}

#[test]
fn shelf_lists_each_finished_pass_by_its_shanghai_date() {
    use afterglow_store::{EventTime, collect_manual, lifecycle::{act, Action}, start_round};
    let mut db = afterglow_store::open(std::path::Path::new(":memory:")).unwrap();
    let work = collect_manual(&mut db,"book","book","重读",ManualState::Completed {start:EventTime::Unknown, finish:EventTime::Date("2023-07-21")}).unwrap();
    db.execute("UPDATE works SET archived_at_ms=1 WHERE work_id=?1",[work]).unwrap();
    assert!(!library_rows(&db,None).unwrap()[0].archived);
    let next = start_round(&mut db,work,Some(1),"again").unwrap();
    act(&mut db,work,Some(next),"finished",Action::Finish{position:"0",target:None}).unwrap();
    db.execute("UPDATE events SET occurred_at_ms=unixepoch('2025-05-31T16:01:00Z')*1000 WHERE event_id='finished'",[]).unwrap();
    let third = start_round(&mut db,work,Some(next),"third").unwrap();
    act(&mut db,work,Some(third),"archive-third",Action::Archive).unwrap();
    let row = library_rows(&db,None).unwrap().pop().unwrap();
    assert!(row.archived);
    assert_eq!((row.outcome.as_str(),row.pass_number),("open",Some(3)));
    assert_eq!(row.completions.iter().map(|pass|(pass.pass_number,pass.day.as_deref())).collect::<Vec<_>>(),[(1,Some("2023-07-21")),(2,Some("2025-06-01"))]);
}

#[test]
fn timeline_pages_one_round_without_inventing_dates_or_duplicating_completion() {
    use afterglow_store::{EventTime, add_note, collect_manual, record_progress, set_initial_goal, start_round};
    let mut db = afterglow_store::open(std::path::Path::new(":memory:")).unwrap();
    let work = collect_manual(&mut db,"w","book","旧作",ManualState::Completed{start:EventTime::Unknown,finish:EventTime::Date("2025-01-01")}).unwrap();
    let first = library_rows(&db,Some(work)).unwrap()[0].round_id.unwrap();
    let prior = serde_json::to_value(timeline_page(&db,work,first,None).unwrap()).unwrap();
    assert_eq!(prior["events"][0]["occurred_on"],"2025-01-01");
    assert!(prior["events"][0]["elapsed_days"].is_null());
    assert!(prior["events"][1]["occurred_at_ms"].is_null() && prior["events"][1]["occurred_on"].is_null());
    let second = start_round(&mut db,work,Some(first),"again").unwrap();
    set_initial_goal(&mut db,second,"章",Some("9")).unwrap();
    record_progress(&mut db,second,"first-progress","3").unwrap();
    for index in 0..30 {add_note(&mut db,work,&format!("note{index}"),&format!("感想{index}")).unwrap();}
    record_progress(&mut db,second,"end","9").unwrap();
    let page = serde_json::to_value(timeline_page(&db,work,second,None).unwrap()).unwrap();
    assert_eq!(page["events"].as_array().unwrap().len(),30);
    assert_eq!(page["events"][0]["position_scaled"],"90");
    assert_eq!(page["events"][0]["completion_kind"],"reached");
    assert_eq!(page["events"][0]["previous_scaled"],"30");
    assert_eq!(page["events"][0]["elapsed_days"],1);
    assert_eq!(page["events"][1]["note_text"],"感想29");
    add_note(&mut db,work,"new","翻页中新增").unwrap();
    let next = serde_json::to_value(timeline_page(&db,work,second,page["next_before"].as_i64()).unwrap()).unwrap();
    assert_eq!(next["events"].as_array().unwrap().len(),3);
    assert_eq!(next["events"][0]["event_id"],"note0");
    assert_eq!(next["events"][1]["previous_scaled"],"0");
    assert_eq!(next["events"][2]["event_id"],"again");
    assert!(next["next_before"].is_null());
    assert!(timeline_page(&db,work+1,second,None).unwrap().events.is_empty());
}

#[test]
fn deleting_a_work_removes_every_pass_and_asset_atomically() {
    use afterglow_store::{EventTime, ManualState, collect_manual, add_note, start_round, lifecycle::{act, Action}};
    let mut db = afterglow_store::open(std::path::Path::new(":memory:")).unwrap();
    let completed = ManualState::Completed {start:EventTime::Date("2025-01-31"), finish:EventTime::Date("2025-02-01")};
    let other = collect_manual(&mut db,"other","book","同名",completed).unwrap();
    let work = collect_manual(&mut db,"delete","book","同名",ManualState::Wanted).unwrap();
    add_note(&mut db,work,"early-note","作品感想").unwrap();
    let first = start_round(&mut db,work,None,"first").unwrap();
    act(&mut db,work,Some(first),"finish-first",Action::Finish{position:"0",target:None}).unwrap();
    let second = start_round(&mut db,work,Some(first),"second").unwrap();
    act(&mut db,work,Some(second),"finish-second",Action::Finish{position:"0",target:None}).unwrap();
    db.execute("INSERT INTO assets(work_id,asset_key,role,media_type,content) VALUES(?1,'cover','cover','image/png',x'01')",[work]).unwrap();
    let detail = library_rows(&db,Some(work)).unwrap().pop().unwrap();
    let identity = detail.identity.unwrap();
    assert_eq!(detail.completions.len(),2);
    db.execute_batch("CREATE TEMP TRIGGER fail_delete BEFORE DELETE ON works BEGIN SELECT RAISE(ABORT,'test'); END").unwrap();
    assert!(remove_entry(&mut db,work,&identity).is_err());
    let counts = |db: &Connection| ["works","rounds","events","assets"].map(|table| db.query_row(&format!("SELECT count(*) FROM {table} WHERE work_id=?1"),[work],|row|row.get::<_,i64>(0)).unwrap());
    assert_eq!(counts(&db),[1,2,5,1]);
    db.execute_batch("DROP TRIGGER fail_delete").unwrap();
    remove_entry(&mut db,work,&identity).unwrap();
    assert_eq!(counts(&db),[0,0,0,0]);
    let survivor = library_rows(&db,Some(other)).unwrap().pop().unwrap();
    assert_eq!(survivor.completions.len(),1);
    assert_eq!(timeline_page(&db,other,survivor.round_id.unwrap(),None).unwrap().events[0].elapsed_days,Some(2));
    let replacement = collect_manual(&mut db,"replacement","book","同名",completed).unwrap();
    assert!(remove_entry(&mut db,replacement,&identity).is_err());
}
