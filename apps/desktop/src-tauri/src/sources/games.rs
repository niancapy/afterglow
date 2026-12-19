use super::{http, text, Card, Fact, Page, Proxy, Url, Value};
#[cfg(windows)]
use super::twitch;
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

#[derive(Serialize, Deserialize)]
pub(crate) struct Package {
    pub(super) id: &'static str,
    pub(super) name: &'static str,
    pub(super) description: &'static str,
    pub(super) version: &'static str,
    pub(super) auth: &'static str,
    pub(super) cover_hosts: Vec<&'static str>,
}

pub(super) static PACKAGES: LazyLock<Vec<Package>> = LazyLock::new(|| {
    [
        include_str!("../../../store-packages/steam.json"),
        #[cfg(windows)]
        include_str!("../../../store-packages/igdb.json"),
    ].into_iter().map(|manifest| serde_json::from_str(manifest).expect("随包游戏来源清单无效")).collect()
});

pub(super) fn package(id: &str) -> Option<&'static Package> {
    PACKAGES.iter().find(|package| package.id == id)
}

fn card(package: &Package, item: &Value, id_key: &str, image: Option<Url>, summary: &str, platforms: String) -> Option<Card> {
    let id = item[id_key].as_u64().filter(|id| *id > 0)?;
    let title = text(&item["name"])?;
    let cover_url = image.filter(|url| http::authorized(package.id, url, true));
    let mut facts = Vec::new();
    if !platforms.is_empty() {facts.push(Fact {label:"平台".into(), value:platforms.clone()});}
    Some(Card {source_id:package.id.into(), source_name:package.name.into(), category:"game".into(),
        external_id:id.to_string(), title:title.into(), summary:summary.into(), version_hint:platforms, facts,
        source_ref:format!("{}:game:{id}", package.id), has_cover:cover_url.is_some(), cover_url,
        identity_conflict:false, previous_cover:None, subject_type:None, search_page:None})
}

fn steam_card(package: &Package, item: &Value, detail: bool) -> Option<Card> {
    let image = ["header_image", "large_capsule_image", "tiny_image"].iter().find_map(|key| text(&item[key]))
        .and_then(|raw| Url::parse(raw).ok());
    let platforms = [("windows","Windows"),("mac","macOS"),("linux","Linux")].into_iter()
        .filter(|(key,_)| item["platforms"][key].as_bool() == Some(true)).map(|(_,label)| label).collect::<Vec<_>>().join("、");
    let mut result = card(package,item,if detail {"steam_appid"} else {"id"},image,text(&item["short_description"]).unwrap_or_default(),platforms)?;
    if detail {result.subject_type = Some("game".into());}
    for (key,label) in [("developers","开发者"),("publishers","发行商")] {
        if let Some(names) = item[key].as_array() {
            let value = names.iter().filter_map(text).collect::<Vec<_>>().join("、");
            if !value.is_empty() {result.facts.push(Fact {label:label.into(),value});}
        }
    }
    if let Some(date) = text(&item["release_date"]["date"]) {result.facts.push(Fact {label:"发售日期".into(),value:date.into()});}
    Some(result)
}

#[cfg(windows)]
fn igdb_card(package: &Package, item: &Value) -> Option<Card> {
    let image = text(&item["cover"]["image_id"]).filter(|id| id.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'_'))
        .and_then(|id| Url::parse(&format!("https://images.igdb.com/igdb/image/upload/t_cover_big/{id}.jpg")).ok());
    let platforms = item["platforms"].as_array().into_iter().flatten().filter_map(|platform| text(&platform["name"])).collect::<Vec<_>>().join("、");
    card(package,item,"id",image,text(&item["summary"]).unwrap_or_default(),platforms)
}

fn page_from(package: &Package, body: &Value, discovery: bool, offset: u32) -> Result<Page,String> {
    let steam = package.id == "steam";
    let rows = if steam {&body[if discovery {"featured_win"} else {"items"}]} else {body};
    let rows = rows.as_array().ok_or("游戏来源返回了无效的列表")?;
    let mut cards = Vec::new();
    let mut skipped = 0;
    for item in rows {
        if steam && !discovery && item["type"] != "app" {skipped += 1; continue;}
        let result = match package.id {
            "steam" => steam_card(package,item,false),
            #[cfg(windows)]
            "igdb" => igdb_card(package,item),
            _ => return Err("不支持的游戏来源".into()),
        };
        if let Some(card) = result {
            if !cards.iter().any(|old: &Card| old.external_id == card.external_id) {cards.push(card);}
        } else {skipped += 1;}
    }
    let next = if !steam && rows.len() == 20 {Some(offset.checked_add(20).ok_or("分页超限")?)} else {None};
    Ok(Page {cards,next,skipped})
}

#[cfg(windows)]
const FIELDS: &str = "fields name,summary,platforms.name,cover.image_id;";

#[cfg(windows)]
fn igdb_search(keyword: &str, offset: u32) -> Result<String,String> {
    if keyword.chars().any(char::is_control) {return Err("关键词含有控制字符".into());}
    let selector = if keyword.is_empty() {"where total_rating_count > 0; sort total_rating_count desc;".to_string()} else {
        format!("search \"{}\";", keyword.replace('\\', "\\\\").replace('"', "\\\""))
    };
    Ok(format!("{FIELDS} {selector} limit 20; offset {offset};"))
}

fn steam_request(endpoint: &str, parameter: Option<(&str, &str)>, proxy: Proxy) -> Result<Value,String> {
    let mut url = Url::parse(&format!("https://store.steampowered.com/api/{endpoint}")).unwrap();
    url.query_pairs_mut().append_pair("l","schinese").append_pair("cc","CN");
    if let Some((key,value)) = parameter {url.query_pairs_mut().append_pair(key,value);}
    let bytes = http::fetch("steam",proxy,url,None,false)?;
    serde_json::from_slice(&bytes).map_err(|_| "Steam 响应不是 JSON".into())
}

pub(super) fn search(package: &Package, keyword: &str, offset: u32, proxy: Proxy) -> Result<Page,String> {
    let body = match package.id {
        "steam" => {
            if offset != 0 {return Err("Steam 只提供一页候选".into());}
            if keyword.is_empty() {steam_request("featured/",None,proxy)?} else {steam_request("storesearch/",Some(("term",keyword)),proxy)?}
        }
        #[cfg(windows)]
        "igdb" => twitch::games(&igdb_search(keyword,offset)?,proxy)?,
        _ => return Err("不支持的游戏来源".into()),
    };
    page_from(package,&body,keyword.is_empty(),offset)
}

pub(super) fn read_detail(package: &Package, original: &Card, proxy: Proxy) -> Result<Value,String> {
    let id = original.external_id.parse::<u64>().map_err(|_| "候选身份无效")?;
    match (package.id, id) {
        ("steam", _) => steam_request("appdetails",Some(("appids",&original.external_id)),proxy),
        #[cfg(windows)]
        ("igdb", id) => twitch::games(&format!("{FIELDS} where id = {id}; limit 1;"),proxy),
        _ => Err("不支持的游戏来源".into()),
    }
}

pub(super) fn detail_from(package: &Package, original: &Card, value: &Value) -> Result<Card,String> {
    let detail = match package.id {
        "steam" => {
            let entry = &value[&original.external_id];
            let data = &entry["data"];
            (entry["success"] == true && data["type"] == "game").then(|| steam_card(package,data,true)).flatten()
        }
        #[cfg(windows)]
        "igdb" => value.as_array().filter(|rows| rows.len() == 1).and_then(|rows| igdb_card(package,&rows[0])),
        _ => return Err("不支持的游戏来源".into()),
    };
    detail.filter(|card| card.source_ref == original.source_ref).ok_or_else(|| format!("{}详情身份或游戏类别与候选不符",package.name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::{Cache, list_sources, supports};
    #[cfg(windows)]
    use super::super::validate_image;
    #[cfg(windows)]
    use afterglow_store::{json::Library, source::collect_source, ManualState};
    use serde_json::json;

    fn verify_live_game(source: &str, keyword: &str, matches_sample: impl Fn(&Card) -> bool) {
        let package = package(source).unwrap();
        let results = search(package, keyword, 0, Proxy::Direct).expect("搜索游戏失败");
        let candidate = results.cards.iter().find(|card| matches_sample(card)).expect("搜索未命中样本");
        let response = read_detail(package, candidate, Proxy::Direct).expect("读取游戏详情失败");
        let detail = detail_from(package, candidate, &response).expect("详情身份不匹配");
        let (mime, bytes) = Cache::default().cover(&detail, Proxy::Direct).expect("游戏封面解码失败");
        let featured = search(package, "", 0, Proxy::Direct).expect("读取游戏推荐失败");
        assert!(!featured.cards.is_empty(), "推荐未返回游戏");
        eprintln!("{source} {}，{mime} {} 字节，推荐 {} 项", detail.external_id, bytes.len(), featured.cards.len());
    }

    #[test]
    #[ignore = "需要直连 Steam 商店和封面 CDN"]
    fn live_steam_game() {
        verify_live_game("steam", "Portal 2", |card| card.external_id == "620");
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "需要已配置的 IGDB 凭据和可达的 Twitch、IGDB 与封面 CDN"]
    fn live_igdb_game() {
        verify_live_game("igdb", "Portal 2", |card| card.title == "Portal 2");
    }

    #[test]
    fn game_packages_route_discovery_search_and_images_by_source() {
        let steam = package("steam").unwrap();
        let sources = list_sources();
        assert_eq!(sources.iter().filter(|source| source.discover).count(),if cfg!(windows) {2} else {1});
        assert!(sources.iter().all(|source| !source.description.trim().is_empty() && !source.categories.is_empty()));
        for source in &sources {
            assert_eq!(source.version, package(source.id).map(|manifest| manifest.version));
            assert_eq!(source.auth, if source.id == "igdb" {"twitch"} else {"none"});
        }
        for package in PACKAGES.iter() {
            assert!(supports(package.id,"game"));
            assert!(!supports(package.id,"screen"));
        }
        let row = json!({"type":"app","id":42,"name":"样本"});
        let page = page_from(steam,&json!({"items":[row,row,{"type":"bundle","id":42,"name":"包"}]}),false,0).unwrap();
        assert_eq!((page.cards.len(),page.skipped,page.next),(1,1,None));
        assert_eq!(page_from(steam,&json!({"featured_win":[row]}),true,0).unwrap().cards[0].source_ref,"steam:game:42");
        for (raw,allowed) in [
            ("https://images.igdb.com/cover",false),
            ("https://shared.fastly.steamstatic.com/cover",true),
            ("https://shared.fastly.steamstatic.com.invalid/cover",false),
        ] {assert_eq!(http::authorized("steam",&Url::parse(raw).unwrap(),true),allowed);}
    }

    #[cfg(target_os = "android")]
    #[test]
    fn android_excludes_igdb_from_lists_commands_and_resource_permissions() {
        assert!(list_sources().iter().all(|source| source.id != "igdb" && source.auth == "none"));
        assert_eq!(super::super::list_store_packages().iter().map(|p| p.id).collect::<Vec<_>>(), ["steam"]);
        assert!(!supports("igdb","game"));
        assert!(super::super::search("igdb","game","样本",0,Proxy::Direct).is_err());
        for (raw,image) in [
            ("https://images.igdb.com/cover",true),
            ("https://id.twitch.tv/oauth2/token",false),
            ("https://api.igdb.com/v4/games",false),
        ] {assert!(!http::authorized("igdb",&Url::parse(raw).unwrap(),image));}
    }

    #[cfg(windows)]
    #[test]
    fn igdb_routes_queries_and_credentials_to_authorized_hosts() {
        let igdb = package("igdb").unwrap();
        let row = json!({"id":42,"name":"样本"});
        assert!(igdb_search("",0).unwrap().contains("sort total_rating_count desc;"));
        assert!(igdb_search("x\";\\",20).unwrap().contains(r#"search "x\";\\"; limit 20; offset 20;"#));
        assert!(igdb_search("\n",0).is_err());
        assert_eq!(page_from(igdb,&json!(vec![row;20]),false,20).unwrap().next,Some(40));
        for (source,raw,image,expected) in [
            ("igdb","https://images.igdb.com/cover",true,true),
            ("igdb","https://id.twitch.tv/oauth2/token",true,false), ("igdb","https://id.twitch.tv/oauth2/token?key=sample",false,false),
            ("igdb","https://api.igdb.com/v4/games",false,true), ("igdb","https://api.igdb.com/v4/other",false,false),
        ] {assert_eq!(http::authorized(source,&Url::parse(raw).unwrap(),image),expected);}
    }

    #[cfg(windows)]
    #[test]
    fn same_game_ids_keep_separate_snapshots_and_verified_local_covers() {
        let dir = tempfile::tempdir().unwrap();
        let open = || Library::new(dir.path().join("library"), dir.path().join("legacy.sqlite3"));
        let cache = Cache::default();
        let mut png = std::io::Cursor::new(Vec::new());
        image::DynamicImage::new_rgb8(1,1).write_to(&mut png,image::ImageFormat::Png).unwrap();
        let bytes = png.into_inner();
        let mime = validate_image(&bytes).unwrap();
        let mut saved = Vec::new();
        for package in PACKAGES.iter() {
            let game = json!({"id":42,"name":"同名游戏","type":"app","cover":{"image_id":"fixture"},"platforms":[{"name":"PC"}]});
            let (search,detail) = if package.id == "steam" {
                (json!({"items":[game]}),json!({"42":{"success":true,"data":{"steam_appid":42,"name":"同名游戏","type":"game","header_image":"https://shared.fastly.steamstatic.com/cover.png"}}}))
            } else {(json!([game]),json!([game]))};
            let original = page_from(package,&search,false,0).unwrap().cards.pop().unwrap();
            cache.remember(original.clone(),false).unwrap();
            if package.id == "steam" {assert!(cache.collectable(&original.source_ref).is_err());}
            let wrong = if package.id == "steam" {json!({"42":{"success":true,"data":{"type":"dlc","steam_appid":42,"name":"同名游戏"}}})} else {json!([{"id":43,"name":"同名游戏"}])};
            assert!(cache.apply_detail(original.clone(),&wrong).is_err());
            assert!(cache.collectable(&original.source_ref).is_err());
            let card = cache.apply_detail(original,&detail).unwrap();
            assert!(card.has_cover);
            cache.covers.lock().unwrap().push_back((card.source_ref.clone(),card.cover_url.clone().unwrap(),(mime,std::sync::Arc::new(bytes.clone()))));
            let cover = cache.cover(&card,Proxy::Direct).unwrap();
            let snapshot = card.snapshot(true);
            let work_id = open().write(None, |db| {
                let id = collect_source(db,&card.work(&snapshot),Some((cover.0,&cover.1)),ManualState::Wanted)?;
                Ok((id,id))
            }).unwrap();
            saved.push((package.id,work_id));
        }
        assert_ne!(saved[0].1,saved[1].1);
        for (source,id) in saved {
            let reopened = open().work_snapshot(id).unwrap();
            let row:(String,String,Vec<u8>) = reopened.db.query_row("SELECT source_id,external_id,content FROM works JOIN assets USING(work_id) WHERE work_id=?1",[id],|row| Ok((row.get(0)?,row.get(1)?,row.get(2)?))).unwrap();
            assert_eq!((row.0.as_str(),row.1.as_str(),row.2.as_slice()),(source,"42",bytes.as_slice()));
        }
    }
}
