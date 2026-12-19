use super::{Card, Fact, IMDB, Page, Proxy, Url, Value, http, text};
use std::fmt::Write;

fn valid_number(digits: &str) -> bool {
    digits.bytes().all(|byte| byte.is_ascii_digit()) && digits.bytes().any(|byte| byte != b'0')
}

pub(super) fn valid_id(id: &str) -> bool {
    id.strip_prefix("tt").is_some_and(valid_number)
}

fn suggestion_url(route: &str, key: &str) -> Result<Url, String> {
    let url = Url::parse(&format!("https://v3.sg.media-imdb.com/suggestion/titles/{route}/{key}.json"))
        .map_err(|_| "IMDb 请求地址无效")?;
    if !http::authorized(IMDB.id, &url, false) { return Err("IMDb 请求地址无效".into()); }
    Ok(url)
}

fn search_url(keyword: &str) -> Result<Url, String> {
    let mut encoded = String::new();
    for byte in keyword.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            encoded.push(char::from(byte));
        } else {
            write!(encoded, "%{byte:02X}").unwrap();
        }
    }
    suggestion_url("x", &encoded)
}

fn cover_url(item: &Value) -> Option<Url> {
    let mut url = Url::parse(text(&item["i"]["imageUrl"])?).ok()?;
    if !http::authorized(IMDB.id, &url, true) { return None; }
    if let Some((prefix, ext)) = url.path().rsplit_once("._V1_.") {
        if ["jpg", "jpeg", "png", "webp"].iter().any(|known| ext.eq_ignore_ascii_case(known)) {
            url.set_path(&format!("{prefix}._V1_UX600_.{ext}"));
        }
    }
    http::authorized(IMDB.id, &url, true).then_some(url)
}

fn card_from(item: &Value) -> Result<Option<Card>, ()> {
    let id = item["id"].as_str().ok_or(())?;
    let title = text(&item["l"]).ok_or(())?;
    if id.strip_prefix("nm").is_some_and(valid_number) { return Ok(None); }
    if !valid_id(id) { return Err(()); }
    let kind = item["qid"].as_str().filter(|kind| !kind.trim().is_empty()).ok_or(())?;
    let label = match kind {
        "movie" => "电影", "tvSeries" => "剧集", "tvMiniSeries" => "迷你剧", "tvMovie" => "电视电影",
        "tvSpecial" => "特别篇", "short" => "短片", "tvShort" => "电视短片", "video" => "影像作品",
        _ => return Ok(None),
    };
    let year = text(&item["yr"]).map(str::to_owned)
        .or_else(|| item["y"].as_u64().filter(|year| *year > 0).map(|year| year.to_string()));
    let version_hint = year.as_ref().map_or_else(|| label.into(), |year| format!("{label} · {year}"));
    let facts = [("类型", Some(label)), ("年份", year.as_deref()), ("主演", text(&item["s"])), ("IMDb ID", Some(id))]
        .into_iter().filter_map(|(label, value)| Some(Fact { label: label.into(), value: value?.into() })).collect();
    let cover_url = cover_url(item);
    Ok(Some(Card {
        source_id: IMDB.id.into(), source_name: IMDB.name.into(), category: "screen".into(), external_id: id.into(),
        title: title.into(), version_hint, facts, summary: String::new(), source_ref: format!("imdb:screen:{id}"),
        has_cover: cover_url.is_some(), cover_url, previous_cover: None, identity_conflict: false, subject_type: Some(kind.into()), search_page: None,
    }))
}

fn page_from(body: &Value) -> Result<Page, String> {
    let rows = match body.get("d") {
        Some(rows) => rows.as_array().ok_or("IMDb 搜索响应缺少结果列表")?.as_slice(),
        None if body.get("v").is_some() && body["q"].is_string() => &[],
        None => return Err("IMDb 搜索响应缺少结果列表".into()),
    };
    let mut cards = Vec::new();
    let mut malformed = 0;
    let mut filtered = 0;
    for row in rows {
        match card_from(row) {
            Ok(Some(card)) => {
                if !cards.iter().any(|old: &Card| old.external_id == card.external_id) { cards.push(card); }
            }
            Ok(None) => filtered += 1,
            Err(()) => malformed += 1,
        }
    }
    if cards.is_empty() && malformed > 0 && filtered == 0 { return Err("IMDb 搜索响应缺少有效影视".into()); }
    Ok(Page { cards, next: None, skipped: malformed + filtered })
}

pub(super) fn search(keyword: &str, offset: u32, proxy: Proxy) -> Result<Page, String> {
    if offset > 0 { return Ok(Page { cards: Vec::new(), next: None, skipped: 0 }); }
    let bytes = http::fetch(IMDB.id, proxy, search_url(keyword)?, None, false)?;
    page_from(&serde_json::from_slice(&bytes).map_err(|_| "IMDb 搜索响应不是 JSON")?)
}

pub(super) fn read_detail(original: &Card, proxy: Proxy) -> Result<Value, String> {
    if original.source_id != IMDB.id || original.category != "screen" || !valid_id(&original.external_id) {
        return Err("IMDb 候选身份无效".into());
    }
    let bytes = http::fetch(IMDB.id, proxy, suggestion_url("t", &original.external_id)?, None, false)?;
    serde_json::from_slice(&bytes).map_err(|_| "IMDb 详情响应不是 JSON".into())
}

pub(super) fn parse_detail(body: &Value, original: &Card) -> Result<Card, String> {
    body["d"].as_array().and_then(|rows| rows.iter().find(|row| row["id"].as_str() == Some(&original.external_id)))
        .and_then(|row| card_from(row).ok().flatten())
        .filter(|detail| detail.source_ref == original.source_ref && (original.subject_type.is_none() || original.subject_type == detail.subject_type))
        .ok_or_else(|| "IMDb 详情身份与搜索卡片不符".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn row(id: &str, kind: &str) -> Value {
        json!({"id":id, "qid":kind, "l":" Sample ", "s":"Actor A, Actor B", "yr":"1994–2004", "y":1994})
    }

    #[test]
    fn title_ids_preserve_leading_zeroes_and_require_nonzero_ascii_digits() {
        for id in ["tt1", "tt0108778", "tt00000000000000000000001"] {
            assert!(valid_id(id), "{id}");
        }
        for id in ["", "tt", "tt0", "tt0000", "TT1", "nm42", "tt١", "tt４２", " tt1", "tt1 ", "tt+1", "tt1/x"] {
            assert!(!valid_id(id), "{id}");
        }
    }

    #[test]
    fn screen_types_share_an_identity_and_preserve_available_facts() {
        for (kind, label) in [("movie", "电影"), ("tvSeries", "剧集"), ("tvMiniSeries", "迷你剧"),
            ("tvMovie", "电视电影"), ("tvSpecial", "特别篇"), ("short", "短片"), ("tvShort", "电视短片"), ("video", "影像作品")] {
            let page = page_from(&json!({"d":[row("tt0108778", kind)]})).unwrap();
            let card = &page.cards[0];
            assert_eq!((card.source_id.as_str(), card.source_name.as_str(), card.category.as_str()), ("imdb", "IMDb", "screen"));
            assert_eq!((card.external_id.as_str(), card.source_ref.as_str(), card.title.as_str()), ("tt0108778", "imdb:screen:tt0108778", "Sample"));
            assert_eq!(card.version_hint, format!("{label} · 1994–2004"));
            assert_eq!(card.subject_type.as_deref(), Some(kind));
            assert_eq!(card.facts.iter().map(|fact| (fact.label.as_str(), fact.value.as_str())).collect::<Vec<_>>(),
                [("类型",label), ("年份","1994–2004"), ("主演","Actor A, Actor B"), ("IMDb ID","tt0108778")]);
            assert!(card.summary.is_empty() && !card.identity_conflict && !card.has_cover && card.search_page.is_none() && card.previous_cover.is_none());
        }
        for (year, hint) in [(json!(1994), "电影 · 1994"), (json!(0), "电影"), (json!(-1), "电影"), (json!(1.5), "电影")] {
            let card = page_from(&json!({"d":[{"id":"tt1","qid":"movie","l":"X","yr":" ","y":year}]})).unwrap().cards.pop().unwrap();
            assert_eq!(card.version_hint, hint);
            assert!(!card.facts.iter().any(|fact| fact.label == "主演"));
        }
    }

    #[test]
    fn pages_distinguish_bad_responses_from_empty_or_filtered_results() {
        for body in [json!({"v":1,"q":"nothing"}), json!({"d":[]})] {
            let page = page_from(&body).unwrap();
            assert_eq!((page.cards.len(), page.skipped, page.next), (0, 0, None));
        }
        for body in [json!({}), json!({"q":"x"}), json!({"v":1,"q":2}), json!({"v":1,"q":"x","d":null}), json!({"d":{}})] {
            assert_eq!(page_from(&body).err().as_deref(), Some("IMDb 搜索响应缺少结果列表"));
        }
        let game_only = page_from(&json!({"d":[row("tt2140553", "videoGame")]})).unwrap();
        assert_eq!((game_only.cards.len(), game_only.skipped, game_only.next), (0, 1, None));
        let mut filtered = vec![json!({"id":"nm42", "l":"Actor"})];
        for kind in ["videoGame", "tvEpisode", "podcastSeries", "podcastEpisode", "musicVideo", "newType"] {
            filtered.push(row("tt000012", kind));
        }
        let page = page_from(&json!({"d":filtered})).unwrap();
        assert_eq!((page.cards.len(), page.skipped, page.next), (0, 7, None));
        let broken = [Value::Null, row("invalid", "movie"), row("tt0", "movie"),
            json!({"id":"tt1","qid":"movie","l":" "}), json!({"id":"tt42","l":"X"})];
        for item in &broken {
            assert_eq!(page_from(&json!({"d":[item]})).err().as_deref(), Some("IMDb 搜索响应缺少有效影视"));
        }
        filtered.extend(broken);
        let page = page_from(&json!({"d":filtered})).unwrap();
        assert_eq!((page.cards.len(), page.skipped), (0, 12));
        filtered.extend([row("tt0108778", "tvSeries"), row("tt0108778", "tvSeries"), row("tt42", "movie")]);
        let page = page_from(&json!({"d":filtered})).unwrap();
        assert_eq!((page.cards.len(), page.cards[0].external_id.as_str(), page.cards[1].external_id.as_str(), page.skipped, page.next), (2, "tt0108778", "tt42", 12, None));
        let exhausted = search("unreachable", 1, Proxy::Custom {ip:"127.0.0.1".parse().unwrap(), port:1.try_into().unwrap()}).unwrap();
        assert_eq!((exhausted.cards.len(), exhausted.skipped, exhausted.next), (0, 0, None));
    }

    #[test]
    fn keywords_occupy_one_rfc3986_path_segment() {
        for (input, encoded) in [("盗梦空间", "%E7%9B%97%E6%A2%A6%E7%A9%BA%E9%97%B4"), ("The Last of Us", "The%20Last%20of%20Us"),
            ("a/b?c#d", "a%2Fb%3Fc%23d"), ("100%", "100%25"), ("../x", "..%2Fx"), ("~._-()", "~._-%28%29")] {
            assert_eq!(search_url(input).unwrap().as_str(), format!("https://v3.sg.media-imdb.com/suggestion/titles/x/{encoded}.json"));
        }
    }

    #[test]
    fn covers_resize_only_the_exact_original_suffix_on_authorized_images() {
        for (input, expected) in [("a._V1_.jpg", "a._V1_UX600_.jpg"), ("a._V1_.JPEG", "a._V1_UX600_.JPEG"),
            ("a._V1_.Png", "a._V1_UX600_.Png"), ("a._V1_.webp?x=1", "a._V1_UX600_.webp?x=1"),
            ("a._V1_.gif", "a._V1_.gif"), ("a._V1_.jpg/b.jpg", "a._V1_.jpg/b.jpg"), ("a._V1_UX300_.jpg", "a._V1_UX300_.jpg"),
            ("a.jpg?x=._V1_.jpg", "a.jpg?x=._V1_.jpg")] {
            let prefix = "https://m.media-amazon.com/images/M/";
            let mut item = row("tt1", "movie");
            item["i"] = json!({"imageUrl":format!("{prefix}{input}")});
            let card = page_from(&json!({"d":[item]})).unwrap().cards.pop().unwrap();
            assert!(card.has_cover);
            assert_eq!(card.cover_url.unwrap().as_str(), format!("{prefix}{expected}"));
        }
        for url in ["https://m.media-amazon.com.other.example/a._V1_.jpg", "http://m.media-amazon.com/a._V1_.jpg", "invalid"] {
            let mut item = row("tt1", "movie");
            item["i"] = json!({"imageUrl":url});
            let card = page_from(&json!({"d":[item]})).unwrap().cards.pop().unwrap();
            assert!(!card.has_cover && card.cover_url.is_none());
        }
    }

    #[test]
    fn detail_requires_the_requested_identity_even_with_neighboring_suggestions() {
        let target = row("tt0108778", "tvSeries");
        let original = page_from(&json!({"d":[target]})).unwrap().cards.pop().unwrap();
        let neighbors = row("tt42", "tvSeries");
        let mut matched = target.clone();
        matched["l"] = json!("Updated title");
        let body = json!({"d":[neighbors, matched]});
        assert_eq!(parse_detail(&body, &original).unwrap().title, "Updated title");
        for bad in [json!({"d":[neighbors]}), json!({}), json!({"d":[row("tt0108778", "tvMiniSeries")]}), json!({"d":[row("tt0108778", "videoGame")]})] {
            assert_eq!(parse_detail(&bad,&original).err().as_deref(), Some("IMDb 详情身份与搜索卡片不符"));
        }
        let movie = page_from(&json!({"d":[row("tt42", "movie")]})).unwrap().cards.pop().unwrap();
        assert_eq!(parse_detail(&json!({"d":[neighbors]}), &movie).err().as_deref(), Some("IMDb 详情身份与搜索卡片不符"));
        let mut changed = original.clone();
        changed.subject_type = None;
        assert!(parse_detail(&body, &changed).is_ok());
        changed.source_ref = "imdb:screen:tt99".into();
        assert_eq!(parse_detail(&body, &changed).err().as_deref(), Some("IMDb 详情身份与搜索卡片不符"));
        for (source, category, id) in [("douban","screen","tt1"),("imdb","game","tt1"),("imdb","screen","../tt1")] {
            let mut changed = original.clone();
            changed.source_id = source.into();
            changed.category = category.into();
            changed.external_id = id.into();
            assert_eq!(read_detail(&changed, Proxy::Direct).err().as_deref(), Some("IMDb 候选身份无效"));
        }
    }

    #[test]
    fn a_new_search_can_verify_an_updated_title_type_after_a_conflict() {
        let cache = super::super::Cache::default();
        let old = row("tt42", "movie");
        let updated = json!({"d":[row("tt42", "tvSeries")]});
        let original = page_from(&json!({"d":[old]})).unwrap().cards.pop().unwrap();
        let key = original.source_ref.clone();
        cache.remember(original.clone(), false).unwrap();
        assert!(cache.apply_detail(original, &updated).is_err());
        cache.remember(page_from(&updated).unwrap().cards.pop().unwrap(), false).unwrap();
        assert!(cache.collectable(&key).is_err());
        cache.apply_detail(cache.lookup(&key).unwrap(), &updated).unwrap();
        assert_eq!(cache.collectable(&key).unwrap().subject_type.as_deref(), Some("tvSeries"));
    }

    #[test]
    #[ignore = "需要直连 IMDb 公开建议接口和封面"]
    fn live_imdb_screen() {
        let mut failures = Vec::new();
        for (keyword, id, title, label) in [("老友记", "tt0108778", "Friends", "剧集"), ("盗梦空间", "tt1375666", "Inception", "电影"),
            ("The Last of Us", "tt3581920", "The Last of Us", "剧集"), ("The Batman", "tt1877830", "The Batman", "电影")] {
            let result = (|| -> Result<(), String> {
                let page = search(keyword, 0, Proxy::Direct).map_err(|error| format!("搜索失败：{error}"))?;
                if keyword == "The Last of Us" && page.cards.iter().any(|card| card.external_id == "tt2140553") {
                    return Err("搜索结果混入同名游戏 tt2140553".into());
                }
                let original = page.cards.iter().find(|card| card.external_id == id).ok_or("搜索未命中指定影视")?;
                let info = read_detail(original, Proxy::Direct).map_err(|error| format!("详情请求失败：{error}"))?;
                let detail = parse_detail(&info, original)?;
                if detail.title != title { return Err(format!("详情标题不符：{}", detail.title)); }
                if !detail.facts.iter().any(|fact| fact.label == "类型" && fact.value == label) {
                    return Err(format!("详情类型与预期的{label}不符"));
                }
                let (mime, bytes) = super::super::Cache::default().cover(&detail, Proxy::Direct)
                    .map_err(|error| format!("封面读取或解码失败：{error}"))?;
                if mime != "image/jpeg" { return Err(format!("封面类型为 {mime}")); }
                if id == "tt1877830" {
                    let (width, _) = image::ImageReader::with_format(std::io::Cursor::new(bytes.as_slice()), image::ImageFormat::Jpeg)
                        .into_dimensions().map_err(|error| error.to_string())?;
                    if width != 600 || !detail.cover_url.as_ref().is_some_and(|url| url.path().contains("._V1_UX600_.")) {
                        return Err(format!("未获得预期的 600px 缩略图，实际宽度 {width}px"));
                    }
                }
                if id == "tt0108778" { reopen_friends(&detail, mime, &bytes); }
                eprintln!("{keyword} {id} {} · {} · JPEG {} 字节", detail.title, detail.version_hint, bytes.len());
                Ok(())
            })();
            if let Err(error) = result { failures.push(format!("{keyword} {id} {error}")); }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }

    #[test]
    fn collected_friends_reopens_with_its_local_cover_and_recorded_episode() {
        let card = page_from(&json!({"d":[{"id":"tt0108778","qid":"tvSeries","l":"Friends"}]})).unwrap().cards.pop().unwrap();
        let mut jpeg = std::io::Cursor::new(Vec::new());
        image::DynamicImage::new_rgb8(2, 3).write_to(&mut jpeg, image::ImageFormat::Jpeg).unwrap();
        reopen_friends(&card, "image/jpeg", jpeg.get_ref());
    }

    fn reopen_friends(card: &Card, mime: &str, cover: &[u8]) {
        use afterglow_store::{EventTime, ManualState, json::Library, read_round, record_progress, set_initial_goal, source::collect_source};
        use std::{fs, time::{SystemTime, UNIX_EPOCH}};
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("afterglow-imdb-{}-{stamp}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let open = || Library::new(dir.clone(), dir.join("legacy.sqlite3"));
        let snapshot = card.snapshot(true);
        let (work_id, round_id) = open().write(None, |db| {
            let work_id = collect_source(db, &card.work(&snapshot), Some((mime, cover)), ManualState::Active {start: EventTime::Unknown})?;
            let round_id = db.query_row("SELECT round_id FROM rounds WHERE work_id=?1", [work_id], |row| row.get(0))?;
            set_initial_goal(db, round_id, "集", Some("24"))?;
            record_progress(db, round_id, "imdb-friends-episode", "5")?;
            Ok((work_id, (work_id, round_id)))
        }).unwrap();
        let reopened = open().work_snapshot(work_id).unwrap();
        let (source, category, id, bytes): (String, String, String, Vec<u8>) = reopened.db.query_row(
            "SELECT source_id,category,external_id,content FROM works JOIN assets USING(work_id) WHERE work_id=?1 AND asset_key='cover'",
            [work_id], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))).unwrap();
        let round = read_round(&reopened.db, round_id).unwrap();
        drop(reopened);
        fs::remove_dir_all(dir).unwrap();
        assert_eq!((source.as_str(), category.as_str(), id.as_str()), ("imdb", "screen", "tt0108778"));
        assert_eq!(bytes.as_slice(), cover);
        assert_eq!((round.unit.as_deref(), round.target_scaled, round.position_scaled), (Some("集"), Some(240), 50));
    }
}
