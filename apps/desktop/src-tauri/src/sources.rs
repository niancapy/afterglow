mod http;
mod douban;
mod imdb;
mod games;
#[cfg(windows)]
pub(crate) mod twitch;
mod qidian;
mod weread;

use crate::{Library, settings::{read_settings, Proxy, SettingsFile}};
use afterglow_store::{EventTime, ManualState, source::{SourceWork, collect_source as save}};
use serde::Serialize;
use serde_json::{Value, json};
use std::{collections::VecDeque, io::Cursor, sync::{Arc, Mutex}, time::{SystemTime, UNIX_EPOCH}};
use tauri::{State, Url};

#[derive(Clone, Serialize)]
pub(crate) struct Source {
    id: &'static str,
    name: &'static str,
    categories: &'static [&'static str],
    description: &'static str,
    version: Option<&'static str>,
    auth: &'static str,
    discover: bool,
}

const BANGUMI: Source = Source { id: "bangumi", name: "Bangumi", description: "查询书目、动画及游戏的作品资料。", version: None, auth: "none", categories: &["book", "screen", "game"], discover:false };
const DOUBAN: Source = Source { id: "douban", name: "豆瓣", description: "查询图书版本和影视条目资料。", version: None, auth: "none", categories: &["book", "screen"], discover:false };
const WEREAD: Source = Source { id: "weread", name: "微信读书", description: "查询出版书和连载作品的书目及目录。", version: None, auth: "none", categories: &["book"], discover:false };
const IMDB: Source = Source { id: "imdb", name: "IMDb", description: "查询电影和剧集的原名、年份及演职员资料。", version: None, auth: "none", categories: &["screen"], discover:false };
const QIDIAN: Source = Source { id: "qidian", name: "起点中文网", description: "查询起点连载书籍的书目和目录资料。", version: None, auth: "none", categories: &["book"], discover:false };
const BUILT_INS: &[Source] = &[BANGUMI, DOUBAN, WEREAD, QIDIAN, IMDB];

#[tauri::command]
pub(crate) fn list_sources() -> Vec<Source> {
    BUILT_INS.iter().cloned().chain(games::PACKAGES.iter().map(|package| Source {
        id: package.id, name: package.name, description: package.description, version: Some(package.version), auth: package.auth, categories: &["game"], discover:true,
    })).collect()
}

#[tauri::command]
pub(crate) fn list_store_packages() -> &'static [games::Package] { &games::PACKAGES }

pub(crate) fn supports(source: &str, category: &str) -> bool {
    BUILT_INS.iter().any(|item| item.id == source && item.categories.contains(&category))
        || category == "game" && games::package(source).is_some()
}

#[derive(Clone, Serialize, serde::Deserialize)]
pub(crate) struct Fact {
    label: String,
    value: String,
}

#[derive(Clone, Serialize)]
pub(crate) struct Card {
    source_id: String,
    source_name: String,
    category: String,
    external_id: String,
    title: String,
    version_hint: String,
    facts: Vec<Fact>,
    summary: String,
    source_ref: String,
    has_cover: bool,
    #[serde(skip)] cover_url: Option<Url>,
    #[serde(skip)] previous_cover: Option<Url>,
    #[serde(skip)] identity_conflict: bool,
    #[serde(skip)] subject_type: Option<String>,
    #[serde(skip)] search_page: Option<Url>,
}

impl Card {
    fn work<'a>(&'a self, snapshot: &'a str) -> SourceWork<'a> {
        SourceWork {source_id:&self.source_id, source_name:&self.source_name, category:&self.category,
            external_id:&self.external_id, title:&self.title, snapshot}
    }

    fn snapshot(&self, has_cover: bool) -> String {
        json!({"title":self.title,"category":self.category,"external_id":self.external_id,
            "version_hint":self.version_hint,"summary":self.summary,"facts":self.facts,"has_cover":has_cover}).to_string()
    }
}

#[derive(Serialize)]
pub(crate) struct Page { cards: Vec<Card>, next: Option<u32>, skipped: usize }

#[derive(Default)]
pub(crate) struct Sources(Arc<Cache>);

type CoverData = (&'static str, Arc<Vec<u8>>);
#[derive(Default)]
struct Cache { cards: Mutex<VecDeque<Card>>, covers: Mutex<VecDeque<(String, Url, CoverData)>> }

impl Cache {
    fn remember(&self, mut card: Card, detail: bool) -> Result<(), String> {
        let mut cards = self.cards.lock().map_err(|_| "来源缓存不可用")?;
        if let Some(index) = cards.iter().position(|old| old.source_ref == card.source_ref) {
            if !detail {
                if card.source_id != IMDB.id || card.subject_type == cards[index].subject_type {return Ok(());}
                card.identity_conflict = true;
            }
            cards.remove(index);
        }
        if cards.len() == 2048 {cards.pop_front();}
        cards.push_back(card);
        Ok(())
    }
    fn lookup(&self, key: &str) -> Result<Card, String> {
        self.cards.lock().map_err(|_| "来源缓存不可用")?.iter().find(|card| card.source_ref == key).cloned().ok_or_else(|| "候选已过期，请重新搜索".into())
    }
    fn collectable(&self, key: &str) -> Result<Card, String> {
        let card = self.lookup(key)?;
        if card.identity_conflict {return Err(format!("{}详情身份冲突，请先重试详情", card.source_name));}
        if card.source_id == "steam" && card.subject_type.as_deref() != Some("game") {return Err("请先读取详情，确认 Steam 条目为游戏后再收藏".into());}
        Ok(card)
    }
    fn apply_detail(&self, mut original: Card, value: &Value) -> Result<Card, String> {
        match detail_from(value, &original) {
            Ok(detail) => {self.remember(detail.clone(), true)?; Ok(detail)}
            Err(error) => {original.identity_conflict = true; self.remember(original, true)?; Err(error)}
        }
    }
    fn cached_cover(&self, card: &Card, url: &Url) -> Option<CoverData> {
        self.covers.lock().ok()?.iter().find(|entry| entry.0 == card.source_ref && &entry.1 == url).map(|entry| entry.2.clone())
    }
    fn cover(&self, card: &Card, proxy: Proxy) -> Result<CoverData, String> {
        let url = card.cover_url.as_ref().ok_or("没有封面")?;
        if let Some(data) = self.cached_cover(card, url) {return Ok(data);}
        let downloaded = http::fetch(&card.source_id, proxy, url.clone(), None, true).and_then(|bytes| Ok((validate_image(&bytes)?, bytes)));
        let (mime,bytes) = match downloaded {
            Ok(data) => data,
            Err(error) => return card.previous_cover.as_ref().and_then(|old| self.cached_cover(card, old)).ok_or(error),
        };
        let data = (mime, Arc::new(bytes));
        let mut covers = self.covers.lock().map_err(|_| "封面缓存不可用")?;
        if covers.len() == 12 {covers.pop_front();}
        covers.push_back((card.source_ref.clone(), url.clone(), data.clone()));
        Ok(data)
    }
}

fn validate_image(bytes: &[u8]) -> Result<&'static str, String> {
    let mut reader = image::ImageReader::new(Cursor::new(bytes)).with_guessed_format().map_err(|_| "封面格式无效")?;
    let mime = match reader.format() {Some(image::ImageFormat::Jpeg) => "image/jpeg", Some(image::ImageFormat::Png) => "image/png", Some(image::ImageFormat::WebP) => "image/webp", _ => return Err("封面格式无效".into())};
    let dimensions = image::ImageReader::with_format(Cursor::new(bytes),reader.format().unwrap()).into_dimensions().map_err(|_| "封面损坏")?;
    if dimensions.0.max(dimensions.1) > 4096 || u64::from(dimensions.0)*u64::from(dimensions.1) > 8_000_000 {return Err("封面尺寸超限".into());}
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(48*1024*1024);
    reader.limits(limits);
    reader.decode().map_err(|_| "封面损坏")?;
    Ok(mime)
}

fn kinds(category: &str) -> Result<&'static [u64], String> {
    match category {"book" => Ok(&[1]), "screen" => Ok(&[2,6]), "game" => Ok(&[4]), _ => Err("作品类别无效".into())}
}
fn text(item: &Value) -> Option<&str> {item.as_str().map(str::trim).filter(|s| !s.is_empty())}

fn fact_label(category: &str, key: &str) -> Option<&'static str> {
    Some(match (category,key) {
        ("book","作者") => "作者",
        ("book","译者" | "翻译" | "翻译者" | "譯者" | "翻訳") => "译者",
        ("book","页数" | "总页数" | "頁數" | "頁数" | "ページ数") => "页数",
        ("book","出版社") => "出版社",
        ("book","版次" | "版本") => "版次",
        ("book","ISBN") => "ISBN",
        ("screen","导演" | "監督") => "导演",
        ("screen","季数" | "季") => "季数",
        ("screen","集数" | "话数") => "集数",
        ("game","开发" | "开发者" | "开发商") => "开发者",
        ("game","版本" | "发行版") => "发行版",
        ("game","平台" | "游戏平台") => "平台",
        ("screen" | "game","发行商" | "发行公司") | ("game","发行") => "发行商",
        _ => return None,
    })
}

fn parse_card(item: &Value, category: &str) -> Option<Card> {
    let id = item["id"].as_u64().filter(|id| *id > 0)?;
    if !kinds(category).ok()?.contains(&item["type"].as_u64()?) {return None;}
    let title = text(&item["name_cn"]).or_else(|| text(&item["name"]))?;
    let cover_url = ["common", "medium", "small"].into_iter().filter_map(|size| text(&item["images"][size]))
        .filter_map(|value| Url::parse(value).ok()).find(|url| http::authorized(BANGUMI.id,url,true));
    let mut clues: Vec<String> = Vec::new();
    let mut facts = Vec::new();
    if let Some(name) = text(&item["name"]).filter(|name| *name != title) {
        facts.push(Fact {label:"原名".into(),value:name.into()});
    }
    if let Some(date) = text(&item["date"]) {
        let label = match category {"book" => "出版日期", "screen" => "播出日期", _ => "发售日期"};
        facts.push(Fact {label:label.into(),value:date.into()});
    }
    for key in ["name", "platform", "date"] {
        if let Some(value) = text(&item[key]).filter(|value| *value != title) {clues.push(value.to_owned());}
    }
    if let Some(fields) = item["infobox"].as_array() {
        for field in fields {
            let label = text(&field["key"]).unwrap_or_default();
            let value = &field["value"];
            let fact_key = fact_label(category,label);
            let value = if let Some(values) = value.as_array() {
                values.iter().filter_map(|item| text(&item["v"])).collect::<Vec<_>>().join("、")
            } else if let Some(value) = text(value) {
                value.to_owned()
            } else if let Some(pages) = value.as_u64().filter(|pages| *pages > 0 && fact_key == Some("页数")) {
                pages.to_string()
            } else {
                continue;
            };
            if value.is_empty() {continue;}
            if ["出版社", "ISBN", "平台", "游戏平台", "作者", "季数"].contains(&label) {
                clues.push(format!("{label} {value}"));
            }
            if let Some(label) = fact_key {
                if !facts.iter().any(|fact| fact.label == label) {
                    facts.push(Fact {label:label.into(),value});
                }
            }
        }
    }
    Some(Card {source_id:BANGUMI.id.into(),source_name:BANGUMI.name.into(),category: category.into(),external_id:id.to_string(),title:title.into(),version_hint:clues.join(" · "),facts, summary:text(&item["summary"]).unwrap_or_default().into(),source_ref:format!("bangumi:{category}:{id}"),has_cover:cover_url.is_some(),cover_url,previous_cover:None,identity_conflict:false,subject_type:None,search_page:None})
}

fn page_from(body: Value, category: &str, offset: u32) -> Result<Page, String> {
    let raw = body["data"].as_array().ok_or("Bangumi 返回了无效的结果列表")?;
    let mut cards = Vec::new();
    let mut skipped = 0;
    for item in raw {
        if let Some(card) = parse_card(item, category) {
            if !cards.iter().any(|old: &Card| old.external_id == card.external_id) {cards.push(card);}
        } else {skipped += 1;}
    }
    let end = offset.checked_add(raw.len().try_into().map_err(|_| "分页超限")?).ok_or("分页超限")?;
    let next = (!raw.is_empty() && body["total"].as_u64().is_none_or(|total| (end as u64) < total)).then_some(end);
    Ok(Page { cards, next, skipped })
}

fn search(source: &str, category: &str, keyword: &str, offset: u32, proxy: Proxy) -> Result<Page, String> {
    if let Some(package) = games::package(source) {
        if category != "game" || keyword.chars().count() > 200 {return Err("游戏搜索参数无效".into());}
        return games::search(package, keyword.trim(), offset, proxy);
    }
    if keyword.trim().is_empty() || keyword.chars().count() > 200 {return Err("请输入不超过 200 字的搜索词".into());}
    if !supports(source, category) {return Err("数据源不支持此类别".into());}
    if source == IMDB.id {return imdb::search(keyword.trim(), offset, proxy);}
    if source == WEREAD.id {return weread::search(keyword.trim(), offset, proxy);}
    if source == QIDIAN.id {return qidian::search(keyword.trim(), offset, proxy);}
    if source == DOUBAN.id {return douban::search(category, keyword.trim(), offset, proxy);}
    let filter = kinds(category)?;
    let url = Url::parse(&format!("https://api.bgm.tv/v0/search/subjects?limit=20&offset={offset}")).unwrap();
    let body = json!({"keyword":keyword.trim(),"sort":"match","filter":{"type":filter}}).to_string();
    let bytes = http::fetch(source,proxy,url,Some(body.as_bytes()),false)?;
    page_from(serde_json::from_slice(&bytes).map_err(|_| "Bangumi 搜索响应不是 JSON")?,category,offset)
}

fn detail_from(value: &Value, original: &Card) -> Result<Card, String> {
    let mut detail = if let Some(package) = games::package(&original.source_id) {
        games::detail_from(package, original, value)?
    } else if original.source_id == DOUBAN.id {
        douban::parse_detail(value, original)?
    } else if original.source_id == WEREAD.id {
        weread::parse_detail(value, original)?
    } else if original.source_id == QIDIAN.id {
        qidian::parse_detail(value, original)?
    } else if original.source_id == IMDB.id {
        imdb::parse_detail(value, original)?
    } else {
        parse_card(value,&original.category).filter(|card| card.source_ref == original.source_ref).ok_or("Bangumi 详情身份与搜索卡片不符")?
    };
    if detail.cover_url.is_none() {detail.cover_url = original.cover_url.clone(); detail.has_cover = original.has_cover;}
    if detail.cover_url != original.cover_url {detail.previous_cover = original.cover_url.clone();} else {detail.previous_cover = original.previous_cover.clone();}
    if detail.version_hint.is_empty() {detail.version_hint = original.version_hint.clone();}
    if detail.summary.is_empty() {detail.summary = original.summary.clone();}
    for fact in &original.facts {
        if matches!(detail.source_id.as_str(), "weread" | "qidian") && matches!(fact.label.as_str(), "当前目录" | "目录条目数")
            && detail.facts.iter().any(|new| matches!(new.label.as_str(), "当前目录" | "目录条目数")) {continue;}
        if !detail.facts.iter().any(|new| new.label == fact.label) {detail.facts.push(fact.clone());}
    }
    Ok(detail)
}

#[tauri::command]
pub(crate) async fn search_page(sources: State<'_, Sources>, file: State<'_, SettingsFile>, source_id: String, category: String, keyword: String, offset: u32) -> Result<Page, String> {
    let proxy = read_settings(file)?.source_proxy(&category, &source_id)?;
    let cache = sources.0.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let page = search(&source_id,&category,&keyword,offset,proxy)?;
        for card in &page.cards {cache.remember(card.clone(),false)?;}
        Ok(page)
    }).await.map_err(|_| "来源搜索中断")?
}

fn read_detail(card: &Card, proxy: Proxy) -> Result<Value, String> {
    if let Some(package) = games::package(&card.source_id) {return games::read_detail(package, card, proxy);}
    if card.source_id == IMDB.id {return imdb::read_detail(card, proxy);}
    if card.source_id == WEREAD.id {return weread::read_detail(card, proxy);}
    if card.source_id == QIDIAN.id {return qidian::read_detail(card, proxy);}
    let bytes = if card.source_id == DOUBAN.id {
        let page = card.search_page.as_ref().ok_or("缺少搜索页面，请重新搜索")?;
        http::fetch_from_page(proxy, douban::detail_url(card)?, page)?
    } else {
        let url = Url::parse(&format!("https://api.bgm.tv/v0/subjects/{}", card.external_id)).unwrap();
        http::fetch(&card.source_id, proxy, url, None, false)?
    };
    let value = serde_json::from_slice(&bytes).map_err(|_| format!("{}暂不可用（详情响应不是 JSON）", card.source_name))?;
    if card.source_id == DOUBAN.id { douban::check_access(&value)?; }
    Ok(value)
}

#[tauri::command]
pub(crate) async fn get_source_detail(sources: State<'_, Sources>, file: State<'_, SettingsFile>, source_ref: String) -> Result<Card, String> {
    let settings = read_settings(file)?;
    let cache = sources.0.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let original = cache.lookup(&source_ref)?;
        let proxy = settings.source_proxy(&original.category, &original.source_id)?;
        let value = read_detail(&original, proxy)?;
        cache.apply_detail(original, &value)
    }).await.map_err(|_| "来源详情读取中断")?
}

#[tauri::command]
pub(crate) async fn read_source_cover(sources: State<'_, Sources>, file: State<'_, SettingsFile>, source_ref: String) -> Result<Vec<u8>, String> {
    let settings = read_settings(file)?;
    let cache = sources.0.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let card = cache.lookup(&source_ref)?;
        let proxy = settings.source_proxy(&card.category, &card.source_id)?;
        Ok((*cache.cover(&card, proxy)?.1).clone())
    }).await.map_err(|_| "封面读取中断")?
}

#[tauri::command]
pub(crate) async fn collect_source(sources: State<'_, Sources>, library: State<'_, Library>, file: State<'_, SettingsFile>, source_ref: String, status: String) -> Result<i64, String> {
    let cache = sources.0.clone();
    let library = library.inner().clone();
    let settings = read_settings(file)?;
    tauri::async_runtime::spawn_blocking(move || {
        let now = EventTime::Instant(SystemTime::now().duration_since(UNIX_EPOCH).map_err(|_| "系统时间无效")?.as_millis() as i64);
        let state = match status.as_str() {"wanted" => ManualState::Wanted, "active" => ManualState::Active{start:now}, "completed" => ManualState::Completed{start:EventTime::Unknown,finish:now}, _ => return Err("收藏状态无效".into())};
        let card = cache.collectable(&source_ref)?;
        let proxy = settings.source_proxy(&card.category, &card.source_id)?;
        let cover = cache.cover(&card, proxy).ok();
        let snapshot = card.snapshot(cover.is_some());
        let work = card.work(&snapshot);
        library.write(None, |db| {
            let id = save(db, &work, cover.as_ref().map(|(mime,bytes)| (*mime,bytes.as_slice())),state)?;
            Ok((id, id))
        }).map_err(|error| error.to_string())
    }).await.map_err(|_| "收藏中断")?
}

async fn refresh_book_source(sources: State<'_, Sources>, library: State<'_, Library>, file: State<'_, SettingsFile>, expected: &'static Source, source_ref: String, work_id: i64) -> Result<(), String> {
    let proxy = read_settings(file)?.source_proxy("book", expected.id)?;
    let cache = sources.0.clone();
    let library = library.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let original = cache.lookup(&source_ref)?;
        if original.source_id != expected.id { return Err(format!("请选择{}条目", expected.name)); }
        let value = read_detail(&original, proxy)?;
        let card = cache.apply_detail(original, &value)?;
        let cover = cache.cover(&card, proxy).ok();
        let snapshot = card.snapshot(cover.is_some());
        library.write(None, |db| {
            afterglow_store::source::refresh_source(db, work_id, &card.work(&snapshot), cover.as_ref().map(|(mime, bytes)| (*mime, bytes.as_slice())))?;
            Ok((work_id, ()))
        }).map_err(|error| error.to_string())
    }).await.map_err(|_| "资料刷新中断")?
}

#[tauri::command]
pub(crate) async fn refresh_weread(sources: State<'_, Sources>, library: State<'_, Library>, file: State<'_, SettingsFile>, source_ref: String, work_id: i64) -> Result<(), String> {
    refresh_book_source(sources, library, file, &WEREAD, source_ref, work_id).await
}

#[tauri::command]
pub(crate) async fn refresh_qidian(sources: State<'_, Sources>, library: State<'_, Library>, file: State<'_, SettingsFile>, source_ref: String, work_id: i64) -> Result<(), String> {
    refresh_book_source(sources, library, file, &QIDIAN, source_ref, work_id).await
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn structured_facts_survive_partial_detail_and_local_collection() {
        let search = parse_card(&json!({"id":42,"type":1,"name":"原名","name_cn":"书名","infobox":[
            {"key":"作者","value":[{"v":"甲"},{"v":"乙"}]},{"key":"ISBN","value":"0123456789"}]}),"book").unwrap();
        let detail = detail_from(&json!({"id":42,"type":1,"name":"原名","name_cn":"书名","date":"2008-01","infobox":[
            {"key":"出版社","value":"出版社 A"},{"key":"翻译","value":[{"v":"丙"},{"v":"丁"}]},{"key":"页数","value":320}]}),&search).unwrap();
        let facts = serde_json::to_value(&detail).unwrap()["facts"].clone();
        for (label,value) in [("原名","原名"),("作者","甲、乙"),("ISBN","0123456789"),("出版社","出版社 A"),("出版日期","2008-01"),("译者","丙、丁"),("页数","320")] {
            assert!(facts.as_array().unwrap().contains(&json!({"label":label,"value":value})));
        }
        let mut db = afterglow_store::open(std::path::Path::new(":memory:")).unwrap();
        for (external_id,snapshot,expected) in [("42",detail.snapshot(false),facts),("43",json!({"version_hint":"第一版"}).to_string(),json!([]))] {
            let work = SourceWork {source_id:"bangumi",source_name:"Bangumi",category:"book",external_id,title:"书名",snapshot:&snapshot};
            let id = save(&mut db,&work,None,ManualState::Wanted).unwrap();
            let saved = crate::library_rows(&db,Some(id)).unwrap().pop().unwrap();
            assert_eq!(serde_json::to_value(saved).unwrap()["facts"],expected);
        }
    }

    #[test]
    fn screen_and_game_fields_are_scoped_to_category() {
        let info = json!([{"key":"导演","value":"导演 A"},{"key":"季数","value":"2"},{"key":"集数","value":"12"},
            {"key":"开发","value":"工作室"},{"key":"平台","value":[{"v":"PC"},{"v":"PS5"}]},{"key":"发行版","value":"初回版"},{"key":"发行商","value":"发行商 A"}]);
        for (kind,category,expected) in [(6,"screen",[("导演","导演 A"),("季数","2"),("集数","12"),("发行商","发行商 A")]),
            (4,"game",[("开发者","工作室"),("平台","PC、PS5"),("发行版","初回版"),("发行商","发行商 A")])] {
            let card = parse_card(&json!({"type":kind,"id":1,"name":"标题","total_episodes":99,"infobox":info}),category).unwrap();
            let facts = serde_json::to_value(card).unwrap()["facts"].as_array().unwrap().clone();
            assert_eq!(facts.len(),4);
            for (label,value) in expected { assert!(facts.contains(&json!({"label":label,"value":value}))); }
        }
    }
    #[test]
    fn pages_count_raw_rows_and_detail_checks_identity() {
        let card=json!({"id":9585,"type":1,"name_cn":"","name":"三体","infobox":[{"key":"出版社","value":[{"v":"重庆出版社"}]}]});
        let page=page_from(json!({"total":40,"data":[card,card,{"type":3}]}),"book",20).unwrap();
        assert_eq!((page.next,page.skipped,page.cards.len()),(Some(23),1,1));
        let first=&page.cards[0]; assert_eq!(first.title,"三体"); assert!(first.version_hint.contains("重庆出版社"));
        assert!(detail_from(&json!({"id":12,"type":1,"name":"三体"}),first).is_err());
        assert!(detail_from(&json!({"id":9585,"type":4,"name":"三体"}),first).is_err());
    }
    #[test]
    fn unauthorized_image_redirect_and_invalid_image_are_rejected() {
        let source=Url::parse("https://lain.bgm.tv/pic/a.jpg").unwrap();
        for target in ["//localhost/a", "https://lain.bgm.tv:81/a", "http://lain.bgm.tv/a", "//lain.bgm.tv.example.com/a"] {
            assert!(!http::authorized("bangumi",&source.join(target).unwrap(),true));
        }
        assert!(http::authorized("bangumi",&source.join("/next").unwrap(),true));
        assert!(validate_image(b"\xff\xd8\xffbroken").is_err());
    }
    #[test]
    fn verified_candidates_and_downloaded_covers_survive_detail_retry() {
        let cache=Cache::default();
        let record=json!({"name":"第一季","type":6,"id":3864,"images":{"common":"https://lain.bgm.tv/3864.jpg"}});
        let card=parse_card(&record,"screen").unwrap();
        cache.remember(card.clone(),false).unwrap();
        assert!(cache.apply_detail(card.clone(),&json!({"id":3865,"type":6,"name":"另一个作品"})).is_err());
        cache.remember(card.clone(),false).unwrap();
        assert!(cache.collectable(&card.source_ref).is_err());
        cache.apply_detail(card.clone(),&record).unwrap();
        let verified=cache.collectable(&card.source_ref).unwrap();
        let mut png=Cursor::new(Vec::new());
        image::DynamicImage::new_rgb8(1,1).write_to(&mut png,image::ImageFormat::Png).unwrap();
        let bytes=Arc::new(png.into_inner());
        cache.covers.lock().unwrap().push_back((card.source_ref.clone(),card.cover_url.clone().unwrap(),(validate_image(&bytes).unwrap(),bytes.clone())));
        let (mime,content)=cache.cover(&verified,Proxy::Direct).unwrap();
        assert_eq!(mime,"image/png"); assert_eq!(content,bytes);
    }
    #[test]
    #[ignore = "uses the configured Windows system proxy and the live Bangumi API"]
    fn live_bangumi_targets() {
        let mut failures=Vec::new();
        for (category,query,id) in [("book","三体","9585"),("screen","老友记","3864"),("game","影之刃零","437526")] {
            let result=(|| -> Result<(),String> {
                let page=search("bangumi",category,query,0,Proxy::System).map_err(|e| format!("搜索首页 {e}"))?;
                let card=page.cards.iter().find(|card| card.external_id == id).ok_or("首屏未命中")?;
                let detail=detail_from(&read_detail(card,Proxy::System).map_err(|e|format!("详情 {e}"))?,card)?;
                if category == "book" && !(detail.version_hint.contains("重庆出版社") && detail.version_hint.contains("9787536692930")) {return Err("书籍版本线索不匹配".into());}
                println!("{category} {id} {} {}",detail.title,detail.version_hint); Ok(())
            })();
            if let Err(error)=result {failures.push(format!("{category} {id} {error}"));}
        }
        assert!(failures.is_empty(),"{}",failures.join("\n"));
    }
}
