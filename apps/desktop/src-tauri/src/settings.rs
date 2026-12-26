use crate::Library;
use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::{fs, io::{self, Write}, net::IpAddr, num::NonZeroU16, path::{Path, PathBuf}};
use tauri::State;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Layout { Compact, Detail, Grid4, Grid5 }

#[derive(Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
enum Theme { #[default] System, Light, Dark }

#[derive(Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
enum DefaultCategory { #[default] Book, Screen, Game, Last }

#[derive(Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
enum ShelfDensity { #[default] Comfortable, Compact }

#[derive(Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
enum ShelfSort { #[default] CreatedDesc, UpdatedDesc, TitleAsc }

#[derive(Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
enum DefaultProgressMode { #[default] Ask, Ongoing }

#[derive(Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
enum WeekStart { #[default] Monday, Sunday }

#[derive(Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
enum StatsDefaultCategory { #[default] All, Book, Screen, Game }

fn default_true() -> bool { true }

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
enum TimeZone {
    #[serde(rename = "Asia/Shanghai")]
    Shanghai,
    #[serde(rename = "UTC")]
    Utc,
    #[serde(rename = "Asia/Tokyo")]
    Tokyo,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(tag = "mode", rename_all = "lowercase", deny_unknown_fields)]
pub(crate) enum Proxy {
    System,
    Direct,
    Custom { ip: IpAddr, port: NonZeroU16 },
}

#[derive(Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Preferences {
    layout: Layout,
    time_zone: TimeZone,
    #[serde(default)]
    theme: Theme,
    #[serde(default)]
    default_category: DefaultCategory,
    #[serde(default)]
    shelf_density: ShelfDensity,
    #[serde(default = "default_true")]
    show_version_hint: bool,
    #[serde(default = "default_true")]
    show_note_preview: bool,
    #[serde(default)]
    shelf_sort: ShelfSort,
    #[serde(default)]
    default_progress_mode: DefaultProgressMode,
    #[serde(default)]
    week_start: WeekStart,
    #[serde(default)]
    stats_default_category: StatsDefaultCategory,
    #[serde(default = "default_true")]
    remember_sidebar: bool,
    #[serde(default = "default_true")]
    sync_notify: bool,
    pub(crate) proxy: Proxy,
    source_enabled: BTreeMap<String, bool>,
    disabled_sources: BTreeMap<String, BTreeSet<String>>,
}

impl Preferences {
    pub(crate) fn source_proxy(&self, category: &str, source: &str) -> Result<Proxy, String> {
        if !crate::sources::supports(source, category) { return Err("数据源不支持此类别".into()); }
        if self.source_enabled.get(source) == Some(&false) {
            return Err("此数据源已停用，请在「设置 → 数据源管理」中启用".into());
        }
        if self.disabled_sources.get(category).is_some_and(|ids| ids.contains(source)) {
            return Err("此类别已停用该数据源，请在数据源设置中启用".into());
        }
        Ok(if source == "bangumi" { self.proxy } else { Proxy::Direct })
    }
}

const DEFAULTS: &str = include_str!("../../default-settings.json");
type Overrides = Map<String, Value>;

fn overrides(path: &Path) -> io::Result<Overrides> {
    let bytes = fs::read(path)?;
    Ok(serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes))?)
}

fn overlay(base: &mut Value, value: &Value) {
    if let (Some(fields), Some(changes)) = (base.as_object_mut(), value.as_object()) {
        for (key, change) in changes {
            overlay(fields.entry(key).or_insert(Value::Null), change);
        }
    } else {
        *base = value.clone();
    }
}

fn effective(user: &Overrides) -> io::Result<Preferences> {
    let mut defaults: Value = serde_json::from_str(DEFAULTS)?;
    for (key, value) in user {
        // Serde 也接受 {"dark":null} 形式的枚举，设置契约只接受字符串。
        if defaults[key].is_string() && !value.is_string() {
            return Err(io::Error::new(io::ErrorKind::InvalidData, format!("{key} 必须是字符串")));
        }
        overlay(&mut defaults[key], value);
    }
    Ok(serde_json::from_value(defaults)?)
}

fn load(path: &Path) -> io::Result<Preferences> {
    effective(&overrides(path)?)
}

fn staging_path(path: &Path) -> PathBuf {
    path.with_extension(format!("{}.tmp", std::process::id()))
}

fn persist(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let staging = staging_path(path);
    let mut file = fs::File::create_new(&staging)?;
    let result = (|| {
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&staging, path)
    })();
    if result.is_err() { let _ = fs::remove_file(&staging); }
    result
}

#[derive(Clone)]
pub(crate) struct SettingsFile {
    path: PathBuf,
    legacy: PathBuf,
}

impl SettingsFile {
    #[cfg(test)]
    pub(crate) fn sync_fixture(root: &Path) -> Self {
        Self { path: root.join("library/settings.json"), legacy: root.join("appdata/settings.json") }
    }
    #[cfg(windows)]
    pub(crate) fn sync_dir(&self) -> PathBuf { self.legacy.with_file_name("sync-v1") }

    #[cfg(windows)]
    pub(crate) fn sync_settings(&self) -> io::Result<(crate::sync::Saved, Proxy)> {
        self.initialize()?;
        let fields = overrides(&self.path)?;
        let value = fields.get("sync").cloned().unwrap_or(serde_json::from_str::<Value>(DEFAULTS)?["sync"].clone());
        Ok((serde_json::from_value(value)?, effective(&fields)?.proxy))
    }

    #[cfg(windows)]
    pub(crate) fn persist_sync(&self, saved: &crate::sync::Saved) -> io::Result<()> {
        let _lock = self.lock()?;
        self.initialize_locked()?;
        let mut fields = overrides(&self.path)?;
        fields.insert("sync".into(),serde_json::to_value(saved)?);
        persist(&self.path,&serde_json::to_vec_pretty(&fields)?)
    }

    pub(crate) fn library(&self) -> Library {
        Library::new(self.path.parent().unwrap().to_owned(), self.legacy.with_file_name("library.sqlite3"))
    }

    #[cfg(target_os = "android")]
    pub(crate) fn for_android(data: PathBuf) -> Self {
        Self {
            path: data.join("Afterglow/settings.json"),
            legacy: data.join("settings.json"),
        }
    }

    #[cfg(windows)]
    pub(crate) fn for_app(config: &tauri::Config) -> io::Result<Self> {
        let documents = dirs::document_dir().ok_or_else(|| io::Error::other("无法定位 Windows 文档目录"))?;
        let roaming = dirs::data_dir().ok_or_else(|| io::Error::other("无法定位应用数据目录"))?;
        Ok(Self {
            path: documents.join(config.product_name.as_deref().unwrap_or("Afterglow")).join("settings.json"),
            legacy: roaming.join(&config.identifier).join("settings.json"),
        })
    }

    fn lock(&self) -> io::Result<fs::File> {
        fs::create_dir_all(self.path.parent().unwrap())?;
        let lock = fs::File::options().create(true).truncate(false).read(true).write(true).open(self.path.with_extension("lock"))?;
        lock.lock()?;
        Ok(lock)
    }

    fn initialize_locked(&self) -> io::Result<()> {
        if self.path.is_file() { return Ok(()); }
        let seed = match fs::read(&self.legacy) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => b"{}\n".to_vec(),
            Err(error) => return Err(error),
        };
        persist(&self.path, &seed)
    }

    pub(crate) fn initialize(&self) -> io::Result<()> {
        if self.path.is_file() { return Ok(()); }
        let _lock = self.lock()?;
        self.initialize_locked()
    }

    fn update(&self, changes: Overrides) -> io::Result<Preferences> {
        let _lock = self.lock()?;
        self.initialize_locked()?;
        let mut user = overrides(&self.path)?;
        effective(&user)?;
        for (key, value) in changes {
            match key.as_str() {
                "sourceEnabled" | "disabledSources" => overlay(user.entry(key).or_insert(Value::Null), &value),
                "layout" | "timeZone" | "proxy" | "theme" | "defaultCategory" | "shelfDensity"
                | "showVersionHint" | "showNotePreview" | "shelfSort" | "defaultProgressMode"
                | "weekStart" | "statsDefaultCategory" | "rememberSidebar" | "syncNotify" => {
                    user.insert(key, value);
                }
                _ => return Err(io::Error::other(format!("未知设置项 {key}"))),
            }
        }
        let settings = effective(&user)?;
        persist(&self.path, &serde_json::to_vec_pretty(&user)?)?;
        Ok(settings)
    }
}

#[tauri::command]
pub(crate) fn read_settings(file: State<SettingsFile>) -> Result<Preferences, String> {
    file.initialize().and_then(|_| load(&file.path)).map_err(|error| format!("settings.json：{error}"))
}

#[tauri::command]
pub(crate) fn save_settings(file: State<SettingsFile>, value: Overrides) -> Result<Preferences, String> {
    file.update(value).map_err(|error| format!("settings.json：{error}"))
}

fn local_cover(db: &Connection, work_id: i64) -> rusqlite::Result<Vec<u8>> {
    db.query_row("SELECT content FROM assets WHERE work_id=?1 AND asset_key='cover'", [work_id], |row| row.get(0))
        .optional().map(Option::unwrap_or_default)
}

#[tauri::command(async)]
pub(crate) fn read_local_cover(library: State<Library>, work_id: i64) -> Result<Vec<u8>, String> {
    let snapshot = library.work_snapshot(work_id).map_err(|error| error.to_string())?;
    local_cover(&snapshot.db, work_id).map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn old_preferences_and_bom_overrides_inherit_the_same_defaults() {
        let old = json!({
            "layout":"grid5", "timeZone":"Asia/Shanghai", "proxy":{"mode":"system"},
            "sourceEnabled":{}, "disabledSources":{}, "sync":{"enabled":false,"target":null},
            "future":{"setting":42}
        });
        let defaults = effective(&Overrides::new()).unwrap();
        assert_eq!(serde_json::from_value::<Preferences>(old.clone()).unwrap(), defaults);
        let dir = tempfile::tempdir().unwrap();
        let file = SettingsFile::sync_fixture(dir.path());
        file.initialize().unwrap();
        fs::write(&file.path, format!("\u{feff}{old}")).unwrap();
        assert_eq!(load(&file.path).unwrap(), defaults);
        let mut expected = old.as_object().unwrap().clone();
        let changes = json!({
            "theme":"dark", "defaultCategory":"last", "shelfDensity":"compact",
            "showVersionHint":false, "showNotePreview":false, "shelfSort":"titleAsc",
            "defaultProgressMode":"ongoing", "weekStart":"sunday", "statsDefaultCategory":"screen",
            "rememberSidebar":false, "syncNotify":false
        });
        for (key, value) in changes.as_object().unwrap() {
            let saved = file.update(Overrides::from_iter([(key.clone(), value.clone())])).unwrap();
            expected.insert(key.clone(), value.clone());
            assert_eq!(overrides(&file.path).unwrap(), expected);
            assert_eq!(load(&file.path).unwrap(), saved);
            assert_eq!(serde_json::to_value(saved).unwrap()[key], *value);
        }
    }

    #[test]
    fn invalid_preferences_never_replace_the_saved_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = SettingsFile::sync_fixture(dir.path());
        file.initialize().unwrap();
        let original = fs::read(&file.path).unwrap();
        for key in [
            "theme", "defaultCategory", "shelfDensity", "showVersionHint", "showNotePreview",
            "shelfSort", "defaultProgressMode", "weekStart", "statsDefaultCategory",
            "rememberSidebar", "syncNotify", "unknown"
        ] {
            for invalid in [Value::Null, json!("invalid"), json!({"dark":null}), json!(1)] {
                assert!(file.update(Overrides::from_iter([(key.into(), invalid)])).is_err(), "{key}");
                assert_eq!(fs::read(&file.path).unwrap(), original);
            }
        }
    }

    #[test]
    fn only_enabled_supported_sources_get_a_route() {
        let settings = effective(serde_json::json!({"disabledSources":{"book":["bangumi"],"screen":["douban"]}}).as_object().unwrap()).unwrap();
        assert_eq!(settings.source_proxy("book", "douban"), Ok(Proxy::Direct));
        assert_eq!(settings.source_proxy("book", "weread"), Ok(Proxy::Direct));
        assert_eq!(settings.source_proxy("screen", "bangumi"), Ok(Proxy::System));
        assert_eq!(settings.source_proxy("screen", "imdb"), Ok(Proxy::Direct));
        for (category, source) in [("book","bangumi"), ("screen","douban"), ("game","douban"), ("screen","weread"), ("game","weread"), ("book","imdb"), ("game","imdb"), ("book","unknown")] {
            assert!(settings.source_proxy(category, source).is_err());
        }
        let settings = effective(serde_json::json!({"disabledSources":{"screen":["imdb"]}}).as_object().unwrap()).unwrap();
        assert!(settings.source_proxy("screen", "imdb").is_err());
        assert_eq!(settings.source_proxy("screen", "douban"), Ok(Proxy::Direct));
    }

    #[test]
    fn global_switch_survives_reopen_without_replacing_category_choices() {
        let dir = std::env::temp_dir().join(format!("afterglow-source-switch-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let file = SettingsFile {path:dir.join("settings.json"), legacy:dir.join("old.json")};
        fs::write(&file.path, r#"{"disabledSources":{"book":["douban"]},"sourceEnabled":{"bangumi":false}}"#).unwrap();
        for enabled in [false, true] {
            file.update(serde_json::json!({"sourceEnabled":{"douban":enabled}}).as_object().unwrap().clone()).unwrap();
            let saved = load(&file.path).unwrap();
            assert!(saved.source_proxy("book", "douban").is_err());
            assert_eq!(saved.source_proxy("screen", "douban").is_ok(), enabled);
            assert!(saved.source_proxy("game", "bangumi").is_err());
            assert_eq!(saved.source_proxy("book", "weread"), Ok(Proxy::Direct));
        }
        let saved = file.update(serde_json::json!({"sourceEnabled":{"weread":false}}).as_object().unwrap().clone()).unwrap();
        assert!(saved.source_proxy("book", "weread").is_err());
        assert!(saved.source_proxy("book", "douban").is_err());
        assert!(saved.source_proxy("game", "bangumi").is_err());
        let saved = file.update(serde_json::json!({"sourceEnabled":{"imdb":false}}).as_object().unwrap().clone()).unwrap();
        assert!(saved.source_proxy("screen", "imdb").is_err());
        assert!(saved.source_proxy("book", "weread").is_err());
        assert!(saved.source_proxy("book", "douban").is_err());
        assert!(saved.source_proxy("game", "bangumi").is_err());
        assert_eq!(saved.source_proxy("screen", "douban"), Ok(Proxy::Direct));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn hand_edited_file_can_override_only_the_time_zone() {
        let path = std::env::temp_dir().join(format!("afterglow-partial-{}.json", std::process::id()));
        fs::write(&path, "\u{feff}{\"timeZone\":\"UTC\"}").unwrap();
        let result = load(&path);
        fs::remove_file(path).unwrap();
        let settings = result.unwrap();
        assert_eq!(settings.layout, Layout::Grid5);
        assert_eq!(settings.time_zone, TimeZone::Utc);
        assert_eq!(settings.proxy, Proxy::System);
    }

    #[test]
    fn layout_and_zone_survive_reopen_and_failed_save() {
        let dir = std::env::temp_dir().join(format!("afterglow-layout-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("settings.json");
        let file = SettingsFile {path: path.clone(), legacy: dir.join("old.json")};
        file.initialize().unwrap();
        assert!(overrides(&path).unwrap().is_empty());
        let settings = load(&path).unwrap();
        assert!(settings.source_proxy("book", "bangumi").is_ok());
        let update = |value: Value| file.update(value.as_object().unwrap().clone());
        update(serde_json::json!({"disabledSources":{"book":["bangumi"]}})).unwrap();
        let saved = load(&path).unwrap();
        assert!(saved.source_proxy("book", "bangumi").is_err());
        assert!(saved.source_proxy("screen", "bangumi").is_ok());
        assert_eq!(saved.source_proxy("book", "douban"), Ok(Proxy::Direct));
        for layout in [Layout::Grid4, Layout::Grid5, Layout::Compact, Layout::Detail] {
            update(serde_json::json!({"layout":layout,"timeZone":"Asia/Tokyo"})).unwrap();
            let saved = load(&path).unwrap();
            assert_eq!(saved.layout, layout);
            assert_eq!(saved.time_zone, TimeZone::Tokyo);
            assert!(saved.source_proxy("book", "bangumi").is_err());
        }
        let staging = staging_path(&path);
        std::fs::create_dir(&staging).unwrap();
        assert!(update(serde_json::json!({"layout":"compact"})).is_err());
        assert_eq!(load(&path).unwrap().layout, Layout::Detail);
        std::fs::remove_dir(staging).unwrap();
        for bad in ["{", "null", "[]", r#"{"layout":"six","timeZone":"UTC"}"#, r#"{"layout":"grid5","timeZone":"bogus"}"#] {
            std::fs::write(&path, bad).unwrap();
            assert!(load(&path).is_err());
            assert!(update(serde_json::json!({"layout":"compact"})).is_err());
            assert_eq!(fs::read_to_string(&path).unwrap(), bad);
        }
        std::fs::remove_file(path.with_extension("lock")).unwrap();
        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn old_preferences_default_to_system_and_custom_requires_a_valid_endpoint() {
        let mut value = serde_json::json!({"layout":"compact","timeZone":"UTC"});
        assert_eq!(effective(value.as_object().unwrap()).unwrap().proxy, Proxy::System);
        for (ip, port, valid) in [("::1", 65535, true), ("127.0.0.1", 1, true), ("localhost", 80, false), ("127.0.0.1", 0, false), ("::1", 65536, false)] {
            value["proxy"] = serde_json::json!({"mode":"custom","ip":ip,"port":port});
            let parsed = effective(value.as_object().unwrap());
            assert_eq!(parsed.is_ok(), valid);
            if let Ok(settings) = parsed { assert_eq!(serde_json::to_value(settings.proxy).unwrap(), value["proxy"]); }
        }
    }

    #[test]
    fn upgrade_then_edit_keeps_manual_fields_and_only_persists_overrides() {
        let dir = std::env::temp_dir().join(format!("afterglow-upgrade-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let file = SettingsFile {path: dir.join("文档/Afterglow/settings.json"), legacy: dir.join("old.json")};
        fs::write(&file.legacy, r#"{"layout":"detail"}"#).unwrap();
        file.initialize().unwrap();
        assert_eq!(load(&file.path).unwrap().layout, Layout::Detail);
        fs::write(&file.path, r#"{"timeZone":"UTC","future":{"x":1},"disabledSources":{"game":["other"]}}"#).unwrap();
        file.initialize().unwrap();
        let changes = serde_json::json!({"disabledSources":{"book":["bangumi"]}});
        let saved = file.update(changes.as_object().unwrap().clone()).unwrap();
        assert_eq!(saved.time_zone, TimeZone::Utc);
        assert_eq!(saved.layout, Layout::Grid5);
        assert_eq!(Value::Object(overrides(&file.path).unwrap()), serde_json::json!({
            "timeZone":"UTC", "future":{"x":1}, "disabledSources":{"game":["other"],"book":["bangumi"]}
        }));
        assert_eq!(fs::read_to_string(&file.legacy).unwrap(), r#"{"layout":"detail"}"#);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn disabled_source_work_keeps_its_local_cover_and_notes_after_restart() {
        let dir = std::env::temp_dir().join(format!("afterglow-offline-cover-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("library.sqlite3");
        let settings = SettingsFile {path:dir.join("文档/Afterglow/settings.json"), legacy:dir.join("settings.json")};
        let mut db = afterglow_store::open(&path).unwrap();
        let image = b"GIF89a\x01\0\x01\0\x80\0\0\0\0\0\xff\xff\xff,\0\0\0\0\x01\0\x01\0\0\x02\x02D\x01\0;";
        let work = afterglow_store::source::SourceWork {source_id:"douban",source_name:"豆瓣",category:"book",external_id:"1",title:"同名",snapshot:r#"{"title":"同名"}"#};
        let first = afterglow_store::source::collect_source(&mut db,&work,Some(("image/gif",image)),afterglow_store::ManualState::Wanted).unwrap();
        let second = afterglow_store::collect_manual_wanted(&mut db,"second","book","同名").unwrap();
        drop(db);
        settings.update(serde_json::json!({"sourceEnabled":{"douban":false}}).as_object().unwrap().clone()).unwrap();
        assert!(load(&settings.path).unwrap().source_proxy("book", "douban").is_err());
        assert_eq!(settings.library().snapshot().unwrap().issues, Vec::<String>::new());
        fs::rename(&path, dir.join("original.sqlite3")).unwrap();
        let library = settings.library();
        let first_snapshot = library.work_snapshot(first).unwrap();
        assert_eq!(local_cover(&first_snapshot.db, first).unwrap(), image);
        assert!(local_cover(&library.work_snapshot(second).unwrap().db, second).unwrap().is_empty());
        let revision = first_snapshot.revision(first).unwrap();
        assert!(crate::edit_work(&library, first, revision, Some(42), |_| Ok(())).is_err());
        crate::edit_work(&library, first, revision, None, |db| afterglow_store::add_note(db, first,"note","离线感想")).unwrap();
        let reopened = settings.library().work_snapshot(first).unwrap();
        assert_eq!(reopened.db.query_row("SELECT note_text FROM events WHERE work_id=?1 AND kind='note'",[first],|row|row.get::<_,String>(0)).unwrap(),"离线感想");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn qidian_defaults_to_direct_and_is_scoped_to_books() {
        let settings = effective(&Overrides::new()).unwrap();
        assert_eq!(settings.source_proxy("book", "qidian"), Ok(Proxy::Direct));
        assert!(settings.source_proxy("screen", "qidian").is_err());
        assert!(settings.source_proxy("game", "qidian").is_err());
        let disabled = effective(serde_json::json!({"sourceEnabled":{"qidian":false}}).as_object().unwrap()).unwrap();
        assert!(disabled.source_proxy("book", "qidian").is_err());
        let category_off = effective(serde_json::json!({"disabledSources":{"book":["qidian"]}}).as_object().unwrap()).unwrap();
        assert!(category_off.source_proxy("book", "qidian").is_err());
    }
}
