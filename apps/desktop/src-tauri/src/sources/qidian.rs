use super::{Card, Fact, Page, Proxy, QIDIAN, Url, Value, http, text};
use serde_json::json;
use std::fmt::Write;

const SSR_MARKER: &str = r#"<script id="vite-plugin-ssr_pageContext" type="application/json">"#;

pub(super) fn valid_id(id: &str) -> bool {
    id.bytes().all(|byte| byte.is_ascii_digit()) && id.bytes().any(|byte| byte != b'0')
}

fn book_id(value: &Value) -> Option<String> {
    match value {
        Value::String(id) if valid_id(id) => Some(id.clone()),
        _ => value.as_u64().filter(|id| *id > 0).map(|id| id.to_string()),
    }
}

fn encode_segment(keyword: &str) -> String {
    let mut encoded = String::new();
    for byte in keyword.bytes() {
        let dot_path = matches!(keyword, "." | "..") && byte == b'.';
        if !dot_path && (byte.is_ascii_alphanumeric() || b"-._~".contains(&byte)) {
            encoded.push(char::from(byte));
        } else {
            write!(encoded, "%{byte:02X}").unwrap();
        }
    }
    encoded
}

fn search_url(keyword: &str, offset: u32) -> Result<Url, String> {
    let page = offset.checked_add(1).ok_or("分页超限")?;
    let segment = encode_segment(keyword);
    let mut url = Url::parse(&format!("https://m.qidian.com/soushu/{segment}.html"))
        .map_err(|_| "起点请求地址无效")?;
    if page > 1 {
        url.query_pairs_mut().append_pair("pageNum", &page.to_string());
    }
    if !http::authorized(QIDIAN.id, &url, false) { return Err("起点请求地址无效".into()); }
    Ok(url)
}

fn detail_url(id: &str) -> Result<Url, String> {
    if !valid_id(id) { return Err("起点候选身份无效".into()); }
    let url = Url::parse(&format!("https://m.qidian.com/book/{id}/")).map_err(|_| "起点请求地址无效")?;
    if !http::authorized(QIDIAN.id, &url, false) { return Err("起点请求地址无效".into()); }
    Ok(url)
}

fn cover_url(raw: Option<&str>) -> Option<Url> {
    let raw = raw?;
    let normalized = if raw.starts_with("//") { format!("https:{raw}") } else { raw.to_owned() };
    Url::parse(&normalized).ok().filter(|url| http::authorized(QIDIAN.id, url, true))
}

fn clean_desc(raw: Option<&str>) -> String {
    let Some(raw) = raw else { return String::new(); };
    let replaced = raw
        .replace("<br />", "\n")
        .replace("<br/>", "\n")
        .replace("<br>", "\n")
        .replace("<BR />", "\n")
        .replace("<BR/>", "\n")
        .replace("<BR>", "\n");
    replaced
        .lines()
        .map(|line| line.trim_matches(|ch: char| ch.is_whitespace() || ch == '\u{3000}'))
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

fn serial_status(raw: Option<&str>) -> Option<&'static str> {
    let status = raw?;
    if status.contains('完') { Some("已完结") }
    else if status.contains("连载") { Some("连载中") }
    else { None }
}

fn category_value(main: Option<&str>, sub: Option<&str>) -> Option<String> {
    match (main, sub) {
        (Some(main), Some(sub)) if main != sub => Some(format!("{main} · {sub}")),
        (Some(main), _) => Some(main.into()),
        (None, Some(sub)) => Some(sub.into()),
        (None, None) => None,
    }
}

fn search_card_from(item: &Value) -> Option<Card> {
    let id = book_id(&item["bid"])?;
    let title = text(&item["bName"])?;
    let author = text(&item["bAuth"]);
    let status = serial_status(text(&item["state"]));
    let cover_url = cover_url(text(&item["imgUrl"]));
    let mut facts = Vec::new();
    if let Some(author) = author { facts.push(Fact { label: "作者".into(), value: author.into() }); }
    if let Some(category) = category_value(text(&item["cat"]), text(&item["subCateName"])) {
        facts.push(Fact { label: "分类".into(), value: category });
    }
    if let Some(status) = status { facts.push(Fact { label: "连载状态".into(), value: status.into() }); }
    if let Some(words) = text(&item["cnt"]) { facts.push(Fact { label: "字数".into(), value: words.into() }); }
    if let Some(chapter) = text(&item["lastChapterName"]) {
        facts.push(Fact { label: "最新章节".into(), value: chapter.into() });
    }
    if let Some(updated) = text(&item["updateTime"]).or_else(|| text(&item["lastUpdateTime"])) {
        facts.push(Fact { label: "更新时间".into(), value: updated.into() });
    }
    let version_hint = [author, status].into_iter().flatten().collect::<Vec<_>>().join(" · ");
    Some(Card {
        source_id: QIDIAN.id.into(), source_name: QIDIAN.name.into(), category: "book".into(),
        source_ref: format!("qidian:book:{id}"), external_id: id, title: title.into(), version_hint,
        facts, summary: clean_desc(text(&item["desc"])), has_cover: cover_url.is_some(), cover_url,
        previous_cover: None, identity_conflict: false, subject_type: None, search_page: None,
    })
}

fn detail_card_from(book: &Value, chapter_count: Option<u64>) -> Option<Card> {
    let id = book_id(&book["bookId"])?;
    let title = text(&book["bookName"])?;
    let author = text(&book["authorName"]);
    let status = serial_status(text(&book["actionStatus"]).or_else(|| text(&book["bookStatus"])));
    let mut facts = Vec::new();
    if let Some(author) = author { facts.push(Fact { label: "作者".into(), value: author.into() }); }
    if let Some(category) = category_value(text(&book["chanName"]), text(&book["subCateName"])) {
        facts.push(Fact { label: "分类".into(), value: category });
    }
    if let Some(status) = status { facts.push(Fact { label: "连载状态".into(), value: status.into() }); }
    if let Some(chapters) = chapter_count.filter(|count| *count > 0) {
        let label = if status == Some("连载中") { "当前目录" } else { "目录条目数" };
        facts.push(Fact { label: label.into(), value: chapters.to_string() });
    }
    if let Some(words) = book["wordsCnt"].as_u64().filter(|words| *words > 0) {
        facts.push(Fact { label: "字数".into(), value: words.to_string() });
    }
    if let Some(chapter) = text(&book["updChapterName"]) {
        facts.push(Fact { label: "最新章节".into(), value: chapter.into() });
    }
    if let Some(updated) = text(&book["updTime"]) {
        facts.push(Fact { label: "更新时间".into(), value: updated.into() });
    }
    let version_hint = [author, status].into_iter().flatten().collect::<Vec<_>>().join(" · ");
    Some(Card {
        source_id: QIDIAN.id.into(), source_name: QIDIAN.name.into(), category: "book".into(),
        source_ref: format!("qidian:book:{id}"), external_id: id, title: title.into(), version_hint,
        facts, summary: clean_desc(text(&book["desc"])), has_cover: false, cover_url: None,
        previous_cover: None, identity_conflict: false, subject_type: None, search_page: None,
    })
}

fn ssr_script(html: &str) -> Option<&str> {
    let after = html.split_once(SSR_MARKER)?.1;
    after.split_once("</script>").map(|(json, _)| json)
}

fn page_from_ssr(ssr: &Value, offset: u32) -> Result<Page, String> {
    if ssr["pageContext"]["_pageId"].as_str() != Some("/src/pages/searchResult/index") {
        return Err("起点搜索页面结构无效".into());
    }
    let info = &ssr["pageContext"]["pageProps"]["pageData"]["bookInfo"];
    let rows = info["records"].as_array().ok_or("起点搜索响应缺少图书列表")?;
    let next = match info["isLast"].as_u64() {
        Some(1) => None,
        Some(0) => {
            if rows.is_empty() { return Err("起点分页游标无效，请重试".into()); }
            Some(offset.checked_add(1).ok_or("分页超限")?)
        }
        _ => return Err("起点分页标记无效".into()),
    };
    let mut cards = Vec::new();
    let mut skipped = 0;
    for row in rows {
        if let Some(card) = search_card_from(row) {
            if !cards.iter().any(|old: &Card| old.external_id == card.external_id) { cards.push(card); }
        } else {
            skipped += 1;
        }
    }
    if cards.is_empty() && !rows.is_empty() { return Err("起点搜索响应缺少有效图书".into()); }
    Ok(Page { cards, next, skipped })
}

fn parse_search_html(bytes: &[u8], offset: u32) -> Result<Page, String> {
    let html = std::str::from_utf8(bytes).map_err(|_| "起点搜索响应编码无效")?;
    let script = ssr_script(html).ok_or("起点搜索页面缺少书目信息")?;
    let ssr: Value = serde_json::from_str(script).map_err(|_| "起点搜索页面的书目信息无效")?;
    page_from_ssr(&ssr, offset)
}

pub(super) fn search(keyword: &str, offset: u32, proxy: Proxy) -> Result<Page, String> {
    let bytes = http::fetch(QIDIAN.id, proxy, search_url(keyword, offset)?, None, false)?;
    parse_search_html(&bytes, offset)
}

fn utf8_prefix(bytes: &[u8]) -> Result<&str, String> {
    match std::str::from_utf8(bytes) {
        Ok(text) => Ok(text),
        Err(error) if error.error_len().is_none() => Ok(std::str::from_utf8(&bytes[..error.valid_up_to()]).unwrap()),
        Err(_) => Err("起点详情编码无效".into()),
    }
}

fn extract_streamed_detail(html: &str) -> Option<Value> {
    let after = html.split_once(SSR_MARKER)?.1;
    let (header, page_data) = after.split_once(r#""pageData":{"#)?;
    if !header.contains(r#""_pageId":"/src/pages/bookDetail/index""#) { return None; }
    let book_start = page_data.strip_prefix(r#""bookInfo":"#)?;
    let mut stream = serde_json::Deserializer::from_str(book_start).into_iter::<Value>();
    let book_info = stream.next()?.ok()?;
    if !book_info.is_object() { return None; }
    let tail = &book_start[stream.byte_offset()..];
    let after_ct = tail.strip_prefix(r#","cTCnt":"#)?;
    let digits_len = after_ct.bytes().take_while(|byte| byte.is_ascii_digit()).count();
    let delimiter = after_ct.as_bytes().get(digits_len).copied()?;
    if digits_len == 0 || !matches!(delimiter, b',' | b'}') { return None; }
    let chapter_count = after_ct[..digits_len].parse::<u64>().ok()?;
    Some(json!({"bookInfo": book_info, "cTCnt": chapter_count}))
}

fn extract_detail(bytes: &[u8]) -> Result<Value, String> {
    let html = utf8_prefix(bytes)?;
    if let Some(script) = ssr_script(html) {
        let ssr: Value = serde_json::from_str(script).map_err(|_| "起点详情页面的书目信息无效")?;
        if ssr["pageContext"]["_pageId"].as_str() != Some("/src/pages/bookDetail/index") {
            return Err("起点详情页面结构无效".into());
        }
        let page_data = &ssr["pageContext"]["pageProps"]["pageData"];
        let book_info = &page_data["bookInfo"];
        book_id(&book_info["bookId"]).ok_or("起点详情缺少书目 ID")?;
        return Ok(json!({"bookInfo": book_info, "cTCnt": page_data["cTCnt"]}));
    }
    let extracted = extract_streamed_detail(html).ok_or("起点详情页面缺少书目信息")?;
    book_id(&extracted["bookInfo"]["bookId"]).ok_or("起点详情缺少书目 ID")?;
    Ok(extracted)
}

pub(super) fn read_detail(original: &Card, proxy: Proxy) -> Result<Value, String> {
    if original.source_id != QIDIAN.id || original.category != "book" || !valid_id(&original.external_id) {
        return Err("起点候选身份无效".into());
    }
    let bytes = http::fetch_until(QIDIAN.id, proxy, detail_url(&original.external_id)?, |chunk| {
        utf8_prefix(chunk).ok().and_then(extract_streamed_detail).is_some()
    })?;
    let detail = extract_detail(&bytes)?;
    let book = &detail["bookInfo"];
    if book_id(&book["bookId"]).as_deref() == Some(original.external_id.as_str()) && text(&book["bookName"]).is_none() {
        return Err("起点详情缺少书名".into());
    }
    Ok(detail)
}

pub(super) fn parse_detail(value: &Value, original: &Card) -> Result<Card, String> {
    let book = &value["bookInfo"];
    let chapters = value["cTCnt"].as_u64();
    detail_card_from(book, chapters)
        .filter(|detail| detail.source_ref == original.source_ref)
        .ok_or_else(|| "起点详情身份与搜索卡片不符".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn wrap_ssr(value: &Value) -> Vec<u8> {
        format!("<!DOCTYPE html><html><body>{SSR_MARKER}{value}</script></body></html>").into_bytes()
    }

    fn search_row(id: u64, title: &str, author: &str, state: &str) -> Value {
        json!({
            "bid": id, "bName": title, "bAuth": author, "cat": "玄幻", "subCateName": "异世大陆",
            "state": state, "cnt": "446.77万字", "lastChapterName": "番外", "updateTime": "2026-08-28",
            "imgUrl": format!("//bookcover.yuewen.com/qdbimg/349573/{id}/180"),
            "desc": "　　第一段<br>　　第二段"
        })
    }

    #[test]
    fn search_parses_ssr_deduplicates_and_tracks_pagination() {
        let first = search_row(1010868264, "诡秘之主", "爱潜水的乌贼", "完结");
        let second = search_row(1035420986, "玄鉴仙族", "季越人", "连载");
        let invalid = json!({"bid": 0, "bName": "坏条目"});
        let ssr = json!({"pageContext": {"_pageId": "/src/pages/searchResult/index", "pageProps": {"pageData": {
            "bookInfo": {"total": 1000, "isLast": 0, "records": [first, first, second, invalid]}
        }}}});
        let page = parse_search_html(&wrap_ssr(&ssr), 0).unwrap();
        assert_eq!((page.cards.len(), page.skipped, page.next), (2, 1, Some(1)));
        assert_eq!(page.cards[0].source_ref, "qidian:book:1010868264");
        assert_eq!(page.cards[0].version_hint, "爱潜水的乌贼 · 已完结");
        assert_eq!(page.cards[0].summary, "第一段\n第二段");
        assert_eq!(page.cards[0].cover_url.as_ref().unwrap().as_str(), "https://bookcover.yuewen.com/qdbimg/349573/1010868264/180");
        assert!(page.cards[0].facts.iter().any(|fact| fact.label == "分类" && fact.value == "玄幻 · 异世大陆"));
        assert!(page.cards[1].facts.iter().any(|fact| fact.label == "连载状态" && fact.value == "连载中"));

        let last_ssr = json!({"pageContext": {"_pageId": "/src/pages/searchResult/index", "pageProps": {"pageData": {
            "bookInfo": {"total": 2, "isLast": 1, "records": [second]}
        }}}});
        assert_eq!(parse_search_html(&wrap_ssr(&last_ssr), 1).unwrap().next, None);
    }

    #[test]
    fn empty_malformed_and_invalid_pagination_are_distinguished() {
        let empty = json!({"pageContext": {"_pageId": "/src/pages/searchResult/index", "pageProps": {"pageData": {
            "bookInfo": {"total": 0, "isLast": 1, "records": []}
        }}}});
        let page = parse_search_html(&wrap_ssr(&empty), 0).unwrap();
        assert_eq!((page.cards.len(), page.skipped, page.next), (0, 0, None));

        for bad in [
            json!({"pageContext": {"_pageId": "/src/pages/_error"}}),
            json!({"pageContext": {"_pageId": "/src/pages/searchResult/index", "pageProps": {"pageData": {"bookInfo": {"isLast": 0, "records": []}}}}}),
            json!({"pageContext": {"_pageId": "/src/pages/searchResult/index", "pageProps": {"pageData": {"bookInfo": {"isLast": 2, "records": []}}}}}),
            json!({"pageContext": {"_pageId": "/src/pages/searchResult/index", "pageProps": {"pageData": {"bookInfo": {"isLast": 1, "records": [{"bid": 0, "bName": "坏"}]}}}}}),
        ] {
            assert!(parse_search_html(&wrap_ssr(&bad), 0).is_err());
        }
        assert!(parse_search_html(b"<html>no ssr</html>", 0).is_err());
    }

    #[test]
    fn keywords_and_pages_encode_into_authorized_urls() {
        assert_eq!(search_url("诡秘之主", 0).unwrap().as_str(), "https://m.qidian.com/soushu/%E8%AF%A1%E7%A7%98%E4%B9%8B%E4%B8%BB.html");
        assert_eq!(search_url("诡秘之主", 1).unwrap().as_str(), "https://m.qidian.com/soushu/%E8%AF%A1%E7%A7%98%E4%B9%8B%E4%B8%BB.html?pageNum=2");
        assert_eq!(search_url("a/b?c#d", 0).unwrap().as_str(), "https://m.qidian.com/soushu/a%2Fb%3Fc%23d.html");
        assert_eq!(search_url("..", 0).unwrap().as_str(), "https://m.qidian.com/soushu/%2E%2E.html");
        assert_eq!(detail_url("1010868264").unwrap().as_str(), "https://m.qidian.com/book/1010868264/");
        for bad in ["", "0", "000", "../1", "10a"] {
            assert!(detail_url(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn detail_handles_complete_html_streamed_prefix_and_identity_conflict() {
        let original = search_card_from(&search_row(1035420986, "玄鉴仙族", "季越人", "连载")).unwrap();
        let full = json!({"pageContext": {"_pageId": "/src/pages/bookDetail/index", "pageProps": {"pageData": {
            "bookInfo": {
                "bookId": 1035420986, "bookName": "玄鉴仙族", "authorName": "季越人",
                "chanName": "仙侠", "subCateName": "修真文明", "actionStatus": "连载中", "bookStatus": "连载",
                "wordsCnt": 6587196, "updTime": "2026-11-28", "updChapterName": "第一千七百章",
                "desc": "　　首段<br>　　次段"
            },
            "cTCnt": 1727,
            "categoryRecomBooks": [{"bookId": 999, "bookName": "推荐书"}]
        }}}});
        let parsed = extract_detail(&wrap_ssr(&full)).unwrap();
        let detail = parse_detail(&parsed, &original).unwrap();
        assert_eq!(detail.title, "玄鉴仙族");
        assert_eq!(detail.summary, "首段\n次段");
        for (label, value) in [("作者", "季越人"), ("分类", "仙侠 · 修真文明"), ("连载状态", "连载中"), ("当前目录", "1727"), ("字数", "6587196"), ("最新章节", "第一千七百章"), ("更新时间", "2026-11-28")] {
            assert!(detail.facts.iter().any(|fact| fact.label == label && fact.value == value), "{label}={value}");
        }

        // Simulate a >2MB page truncated mid-UTF-8 after bookInfo + cTCnt before </script>
        let mut prefix = format!(r#"<!DOCTYPE html><body>{SSR_MARKER}{{"pageContext":{{"_pageId":"/src/pages/bookDetail/index","pageProps":{{"pageData":{{"bookInfo":{{"bookId":1035420986,"bookName":"玄鉴仙族","authorName":"季越人","actionStatus":"已经完本","wordsCnt":6600000,"desc":"完结简介"}},"cTCnt":1800,"bookAlbum":"中文"#).into_bytes();
        prefix.pop(); // cut a multibyte UTF-8 char at the tail
        let streamed = extract_detail(&prefix).unwrap();
        let finished = parse_detail(&streamed, &original).unwrap();
        assert!(finished.facts.iter().any(|fact| fact.label == "连载状态" && fact.value == "已完结"));
        assert!(finished.facts.iter().any(|fact| fact.label == "目录条目数" && fact.value == "1800"));

        let mut wrong = parsed;
        wrong["bookInfo"]["bookId"] = json!(999);
        assert_eq!(parse_detail(&wrong, &original).err().as_deref(), Some("起点详情身份与搜索卡片不符"));
    }

    #[test]
    #[ignore = "需要直连起点移动站公开网页和封面"]
    fn live_qidian_books() {
        for (keyword, id, title, author) in [
            ("诡秘之主", "1010868264", "诡秘之主", "爱潜水的乌贼"),
            ("玄鉴仙族", "1035420986", "玄鉴仙族", "季越人"),
        ] {
            let first = search(keyword, 0, Proxy::Direct).unwrap_or_else(|error| panic!("{keyword} 搜索失败：{error}"));
            if keyword == "诡秘之主" {
                let next = first.next.expect("诡秘之主首页缺少下一页");
                let second = search(keyword, next, Proxy::Direct).expect("诡秘之主第二页搜索失败");
                assert!(second.cards.iter().any(|card| !first.cards.iter().any(|old| card.source_ref == old.source_ref)), "诡秘之主第二页没有新书");
            }
            let original = first.cards.iter().find(|card| card.external_id == id).expect("搜索未找到指定书籍");
            let info = read_detail(original, Proxy::Direct).unwrap_or_else(|error| panic!("{keyword} 详情失败：{error}"));
            let detail = super::super::detail_from(&info, original).expect("详情身份不符");
            assert_eq!(detail.title, title);
            assert!(detail.facts.iter().any(|fact| fact.label == "作者" && fact.value == author));
            assert!(detail.facts.iter().any(|fact| matches!(fact.label.as_str(), "当前目录" | "目录条目数")));
            let cover = super::super::Cache::default().cover(&detail, Proxy::Direct).unwrap_or_else(|error| panic!("{keyword} 封面解码失败：{error}"));
            assert_eq!(cover.0, "image/jpeg");
            if id == "1010868264" { reopen_collected_novel(&detail, cover.0, &cover.1); }
            eprintln!("{keyword} {id} 搜索、详情、封面通过（JPEG {} 字节）", cover.1.len());
        }
    }

    fn reopen_collected_novel(card: &Card, mime: &str, cover: &[u8]) {
        use afterglow_store::{EventTime, ManualState, json::Library, read_round, record_progress, set_initial_goal, source::collect_source};
        use std::{fs, time::{SystemTime, UNIX_EPOCH}};
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("afterglow-qidian-{}-{stamp}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let open = || Library::new(dir.clone(), dir.join("legacy.sqlite3"));
        let snapshot = card.snapshot(true);
        let (work_id, round_id) = open().write(None, |db| {
            let id = collect_source(db, &card.work(&snapshot), Some((mime, cover)), ManualState::Active { start: EventTime::Unknown })?;
            let round = db.query_row("SELECT round_id FROM rounds WHERE work_id=?1", [id], |row| row.get(0))?;
            set_initial_goal(db, round, "章", Some("100"))?;
            record_progress(db, round, "qidian-online-progress", "9")?;
            Ok((id, (id, round)))
        }).unwrap();
        let reopened = open().work_snapshot(work_id).unwrap();
        let (source, id, bytes): (String, String, Vec<u8>) = reopened.db.query_row(
            "SELECT source_id,external_id,content FROM works JOIN assets USING(work_id) WHERE work_id=?1 AND asset_key='cover'",
            [work_id], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?))).unwrap();
        assert_eq!((source.as_str(), id.as_str(), bytes.as_slice()), ("qidian", "1010868264", cover));
        assert_eq!(read_round(&reopened.db, round_id).unwrap().position_scaled, 90);
        drop(reopened);
        fs::remove_dir_all(dir).unwrap();
    }
}
