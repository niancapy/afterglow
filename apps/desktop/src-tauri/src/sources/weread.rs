use super::{Card, Fact, Page, Proxy, Url, Value, WEREAD, http, text};
use serde::Deserialize;

fn book_id(book: &Value) -> Option<&str> {
    book["bookId"].as_str().filter(|id| id.bytes().all(|byte| byte.is_ascii_digit()) && id.bytes().any(|byte| byte != b'0'))
}

fn card_from(book: &Value) -> Option<Card> {
    let id = book_id(book)?;
    let title = text(&book["title"])?;
    let cover_url = text(&book["cover"]).and_then(|raw| Url::parse(raw).ok()).filter(|url| http::authorized(WEREAD.id,url,true));
    let search_page = text(&book["readerLink"]).and_then(|raw| Url::parse(raw).ok())
        .filter(|url| url.path().starts_with("/web/reader/") && http::authorized(WEREAD.id,url,false));
    let mut facts = Vec::new();
    for (key,label) in [("author","作者"),("publisher","出版社"),("isbn","ISBN"),("category","分类")] {
        if let Some(value) = text(&book[key]) { facts.push(Fact { label:label.into(), value:value.into() }); }
    }
    let serial_status = match (book["ispub"].as_u64(), book["finished"].as_u64()) {
        (Some(2),Some(0)) => Some("连载中"),
        (Some(2),Some(1)) => Some("已完结"),
        _ => None,
    };
    if let Some(value) = serial_status { facts.push(Fact { label:"连载状态".into(), value:value.into() }); }
    let chapter_label = if serial_status == Some("连载中") { "当前目录" } else { "目录条目数" };
    for (key,label) in [("chapterSize",chapter_label),("totalWords","字数")] {
        if let Some(number) = book[key].as_u64() { facts.push(Fact { label:label.into(), value:number.to_string() }); }
    }
    Some(Card {
        source_id:WEREAD.id.into(), source_name:WEREAD.name.into(), category:"book".into(), external_id:id.into(),
        title:title.into(), version_hint:[text(&book["author"]),text(&book["publisher"])].into_iter().flatten().collect::<Vec<_>>().join(" · "),
        facts, summary:text(&book["intro"]).unwrap_or_default().into(), source_ref:format!("weread:book:{id}"),
        has_cover:cover_url.is_some(), cover_url, previous_cover:None, identity_conflict:false, subject_type:None, search_page,
    })
}

fn page_from(body: &Value, offset: u32) -> Result<Page, String> {
    let rows = body["books"].as_array().ok_or("微信读书搜索响应缺少图书列表")?;
    let next = match body["hasMore"].as_u64() {
        Some(0) => None,
        Some(1) => Some(rows.last().and_then(|row| row["searchIdx"].as_u64()).and_then(|idx| u32::try_from(idx).ok())
            .filter(|idx| *idx > offset).ok_or("微信读书分页游标无效，请重试")?),
        _ => return Err("微信读书分页标记无效".into()),
    };
    let mut cards = Vec::new();
    let mut skipped = 0;
    for row in rows {
        let book = &row["bookInfo"];
        let card = (row["type"].as_u64() == Some(0) && book["type"].as_u64() == Some(0)).then(|| card_from(book)).flatten();
        if let Some(card) = card {
            if !cards.iter().any(|old: &Card| old.external_id == card.external_id) { cards.push(card); }
        } else { skipped += 1; }
    }
    if cards.is_empty() && !rows.is_empty() { return Err("微信读书搜索响应缺少有效图书".into()); }
    Ok(Page { cards, next, skipped })
}

pub(super) fn search(keyword: &str, offset: u32, proxy: Proxy) -> Result<Page, String> {
    let mut url = Url::parse("https://weread.qq.com/web/search/global").unwrap();
    url.query_pairs_mut().append_pair("keyword", keyword).append_pair("count", "5").append_pair("maxIdx", &offset.to_string());
    let bytes = http::fetch(WEREAD.id,proxy,url,None,false)?;
    page_from(&serde_json::from_slice(&bytes).map_err(|_| "微信读书搜索响应不是 JSON")?,offset)
}

fn reader_book(bytes: &[u8]) -> Result<Value, String> {
    #[derive(Deserialize)]
    struct State { reader: Reader }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Reader { book_info: Value }

    let html = std::str::from_utf8(bytes).map_err(|_| "微信读书详情编码无效")?;
    let data = html.split_once("window.__INITIAL_STATE__").and_then(|(_,rest)| rest.trim_start().strip_prefix('='))
        .ok_or("微信读书详情页面缺少书目信息")?;
    let book = State::deserialize(&mut serde_json::Deserializer::from_str(data))
        .map_err(|_| "微信读书详情页面的书目信息无效")?.reader.book_info;
    book_id(&book).ok_or("微信读书详情缺少书目 ID")?;
    Ok(book)
}

pub(super) fn read_detail(original: &Card, proxy: Proxy) -> Result<Value, String> {
    let url = original.search_page.clone().ok_or("微信读书候选缺少有效的阅读器链接")?;
    let book = reader_book(&http::fetch(WEREAD.id,proxy,url,None,false)?)?;
    if book_id(&book) == Some(&original.external_id) && text(&book["title"]).is_none() {
        return Err("微信读书详情缺少书名".into());
    }
    Ok(book)
}

pub(super) fn parse_detail(book: &Value, original: &Card) -> Result<Card, String> {
    let mut detail = card_from(book).filter(|card| card.source_ref == original.source_ref).ok_or("微信读书详情身份与搜索卡片不符")?;
    detail.search_page = original.search_page.clone();
    Ok(detail)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn row(id: &str, title: &str, author: &str, index: u32) -> Value {
        json!({"searchIdx":index,"type":0,"bookInfo":{"bookId":id,"type":0,"title":title,"author":author,
            "readerLink":"https://weread.qq.com/web/reader/85c3206071658c6e85cdd1c"}})
    }

    #[test]
    fn raw_cursor_survives_filtering_deduplication_and_an_oversized_page() {
        let first = row("23432302", "九星毒奶", "育", 1);
        let other = row("42", "另一本书", "九星毒奶", 5);
        let unknown = json!({"type":3,"bookInfo":first["bookInfo"],"searchIdx":8});
        let rows = json!([first, first, other, other, other, other, unknown]);
        let result = page_from(&json!({"books":rows,"hasMore":1,"authors":[other]}), 0).unwrap();
        assert_eq!((result.cards.len(), result.skipped, result.next), (2,1,Some(8)));
        assert_eq!(result.cards[0].source_ref, "weread:book:23432302");
        assert_eq!(result.cards[1].title, "另一本书");
        assert!(result.cards[1].facts.iter().any(|fact| fact.label == "作者" && fact.value == "九星毒奶"));
        assert_eq!(page_from(&json!({"books":rows,"hasMore":0}), 0).unwrap().next, None);
    }

    #[test]
    fn bad_rows_and_stalled_cursors_are_retryable_errors() {
        assert_eq!(page_from(&json!({"books":[],"hasMore":0}), 5).unwrap().next, None);
        for response in [json!({"books":[],"hasMore":1}), json!({"books":[row("../42","错","甲",6)],"hasMore":0}),
            json!({"books":[row("42","书","甲",5)],"hasMore":1}), json!({"books":[]})] {
            assert!(page_from(&response,5).is_err());
        }
    }

    #[test]
    fn reader_identity_comes_from_book_info_and_trailing_script_is_ignored() {
        let book = row("42","连载书","育",1);
        let original = page_from(&json!({"books":[book],"hasMore":0}), 0).unwrap().cards.pop().unwrap();
        let html = r#"<script>window.__INITIAL_STATE__ = {"recommendation":{"bookId":"99"},"reader":{"bookInfo":{"bookId":"42","title":"连载书","type":0,"ispub":2,"finished":0,"chapterSize":56,"totalWords":74,"isbn":"","publisher":""}}};after();</script>"#;
        let mut info = reader_book(html.as_bytes()).unwrap();
        let detail = parse_detail(&info,&original).unwrap();
        for (label,value) in [("连载状态","连载中"),("当前目录","56"),("字数","74")] {
            assert!(detail.facts.iter().any(|fact| fact.label == label && fact.value == value));
        }
        assert!(!detail.facts.iter().any(|fact| matches!(fact.label.as_str(),"出版社"|"ISBN")));
        info["bookId"] = json!("99");
        assert!(parse_detail(&info,&original).is_err());
        for malformed in ["<script>newReader()</script>", "window.__INITIAL_STATE__={\"reader\":{}}", "window.__INITIAL_STATE__={oops}"] {
            assert!(reader_book(malformed.as_bytes()).is_err());
        }
    }

    #[test]
    #[ignore = "需要直连微信读书公开网页和封面"]
    fn live_weread_books() {
        for (keyword,id,title,author) in [("三体","695233","三体全集（全三册）","刘慈欣"),("九星毒奶","23432302","九星毒奶","育")] {
            let first = search(keyword,0,Proxy::Direct).unwrap_or_else(|error| panic!("{keyword} 搜索失败：{error}"));
            if keyword == "三体" {
                let next = first.next.expect("三体首页缺少下一页");
                let second = search(keyword,next,Proxy::Direct).expect("三体第二页搜索失败");
                assert!(second.cards.iter().any(|card| !first.cards.iter().any(|old| card.source_ref == old.source_ref)), "三体第二页没有新书");
            }
            let original = first.cards.iter().find(|card| card.external_id == id).expect("搜索未找到指定版本");
            let info = read_detail(original,Proxy::Direct).unwrap_or_else(|error| panic!("{keyword} 详情失败：{error}"));
            let detail = parse_detail(&info,original).expect("详情身份不符");
            assert_eq!(detail.title,title);
            assert!(detail.facts.iter().any(|fact| fact.label == "作者" && fact.value == author));
            let cover = super::super::Cache::default().cover(&detail,Proxy::Direct).unwrap_or_else(|error| panic!("{keyword} 封面解码失败：{error}"));
            assert_eq!(cover.0,"image/jpeg");
            if id == "23432302" { reopen_collected_novel(&detail,cover.0,&cover.1); }
            eprintln!("{keyword} {id} 搜索、详情、封面通过");
        }
    }

    fn reopen_collected_novel(card: &Card, mime: &str, cover: &[u8]) {
        use afterglow_store::{EventTime, ManualState, json::Library, read_round, record_progress, set_initial_goal, source::collect_source};
        use std::{fs, time::{SystemTime, UNIX_EPOCH}};
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("afterglow-weread-{}-{stamp}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let open = || Library::new(dir.clone(),dir.join("legacy.sqlite3"));
        let snapshot = card.snapshot(true);
        let (work_id,round_id) = open().write(None, |db| {
            let id = collect_source(db,&card.work(&snapshot),Some((mime,cover)),ManualState::Active {start:EventTime::Unknown})?;
            let round = db.query_row("SELECT round_id FROM rounds WHERE work_id=?1", [id], |row| row.get(0))?;
            set_initial_goal(db,round,"章",Some("100"))?;
            record_progress(db,round,"weread-online-progress","9")?;
            Ok((id,(id,round)))
        }).unwrap();
        let reopened = open().work_snapshot(work_id).unwrap();
        let (source,id,bytes): (String,String,Vec<u8>) = reopened.db.query_row(
            "SELECT source_id,external_id,content FROM works JOIN assets USING(work_id) WHERE work_id=?1 AND asset_key='cover'",
            [work_id], |row| Ok((row.get(0)?,row.get(1)?,row.get(2)?))).unwrap();
        assert_eq!((source.as_str(),id.as_str(),bytes.as_slice()),("weread","23432302",cover));
        assert_eq!(read_round(&reopened.db,round_id).unwrap().position_scaled,90);
        drop(reopened);
        fs::remove_dir_all(dir).unwrap();
    }
}
