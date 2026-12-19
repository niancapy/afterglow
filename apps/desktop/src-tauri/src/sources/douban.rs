use super::{Card, DOUBAN, Fact, Page, Proxy, Url, Value, http, text};

fn accepts(category: &str, kind: &str) -> bool {
    matches!((category, kind), ("book", "book") | ("screen", "movie" | "tv"))
}

fn valid_id(id: &str) -> bool {
    id.bytes().all(|byte| byte.is_ascii_digit()) && id.bytes().any(|byte| byte != b'0')
}

fn fact_value(value: &Value) -> Option<String> {
    if let Some(items) = value.as_array() {
        let names: Vec<_> = items.iter().filter_map(|item| text(item).or_else(|| text(&item["name"]))).collect();
        return (!names.is_empty()).then(|| names.join("、"));
    }
    text(value).map(String::from).or_else(|| value.as_u64().filter(|number| *number > 0).map(|number| number.to_string()))
}

fn card_from(item: &Value, category: &str, kind: &str, page: &Url) -> Option<Card> {
    if !accepts(category, kind) { return None; }
    let id = match &item["id"] {
        Value::String(value) if valid_id(value) => value.clone(),
        number => number.as_u64().filter(|value| *value > 0)?.to_string(),
    };
    let title = text(&item["title"])?;
    let cover_url = [&item["cover_url"], &item["pic"]["large"], &item["pic"]["normal"]].into_iter()
        .filter_map(text).filter_map(|value| Url::parse(value).ok()).find(|url| http::authorized(DOUBAN.id, url, true));
    let mut facts = Vec::new();
    let fields = if category == "book" {
        &[("author","作者"), ("translator","译者"), ("press","出版社"), ("edition","版次"), ("pubdate","出版日期"), ("pages","页数")][..]
    } else {
        &[("original_title","原名"), ("year","年份"), ("directors","导演"), ("season","季数")][..]
    };
    for &(key, label) in fields {
        if let Some(value) = fact_value(&item[key]) { facts.push(Fact { label:label.into(), value }); }
    }
    if category == "book" && let Some(isbn) = text(&item["isbn"]) {
        facts.push(Fact {label:"ISBN".into(), value:isbn.into()});
    }
    if kind == "tv" && let Some(episodes) = item["episodes_count"].as_u64().filter(|count| *count > 0) {
        facts.push(Fact {label:"集数".into(), value:episodes.to_string()});
    }
    Some(Card {
        source_id:DOUBAN.id.into(), source_name:DOUBAN.name.into(), category:category.into(),
        source_ref:format!("douban:{category}:{id}"), external_id:id, title:title.into(),
        version_hint:text(&item["card_subtitle"]).unwrap_or_default().into(), facts,
        summary:text(&item["intro"]).unwrap_or_default().into(), has_cover:cover_url.is_some(), cover_url,
        previous_cover:None, identity_conflict:false, subject_type:Some(kind.into()), search_page:Some(page.clone()),
    })
}

pub(super) fn check_access(body: &Value) -> Result<(), String> {
    if text(&body["banned"]).is_some() || body["code"].as_i64().is_some_and(|code| code != 0) {
        return Err("豆瓣暂不可用".into());
    }
    Ok(())
}

fn page_from(body: &Value, category: &str, offset: u32, page: &Url) -> Result<Page, String> {
    check_access(body)?;
    let raw = body["items"].as_array().ok_or("豆瓣搜索响应缺少结果列表")?;
    let total = body["total"].as_u64().ok_or("豆瓣搜索响应缺少总数")?;
    let mut cards = Vec::new();
    let mut skipped = 0;
    for row in raw {
        let Some(card) = text(&row["target_type"]).and_then(|kind| card_from(&row["target"], category, kind, page)) else {
            skipped += 1;
            continue;
        };
        if !cards.iter().any(|prior: &Card| prior.source_ref == card.source_ref) { cards.push(card); }
    }
    if cards.is_empty() && !raw.is_empty() { return Err("豆瓣搜索响应缺少有效条目".into()); }
    let end = offset.checked_add(u32::try_from(raw.len()).map_err(|_| "分页超限")?).ok_or("分页超限")?;
    let next = (!raw.is_empty() && u64::from(end) < total).then_some(end);
    Ok(Page {cards, next, skipped})
}

pub(super) fn search(category: &str, keyword: &str, offset: u32, proxy: Proxy) -> Result<Page, String> {
    let kind = match category { "book" => "book", "screen" => "movie", _ => return Err("豆瓣不支持该类别".into()) };
    let mut page = Url::parse("https://m.douban.com/search/").unwrap();
    page.query_pairs_mut().append_pair("query", keyword).append_pair("type", kind);
    let html = http::fetch(DOUBAN.id, proxy, page.clone(), None, false)?;
    if !std::str::from_utf8(&html).is_ok_and(|html| html.contains("class=\"search-bd\"") && html.contains("name=\"query\"")) {
        return Err("豆瓣暂不可用".into());
    }
    let mut url = Url::parse(&format!("https://m.douban.com/rexxar/api/v2/search/{kind}")).unwrap();
    url.query_pairs_mut().append_pair("q", keyword).append_pair("start", &offset.to_string()).append_pair("count", "20");
    let bytes = http::fetch_from_page(proxy, url, &page)?;
    page_from(&serde_json::from_slice(&bytes).map_err(|_| "豆瓣暂不可用（搜索响应不是 JSON）")?, category, offset, &page)
}

pub(super) fn detail_url(original: &Card) -> Result<Url, String> {
    let kind = original.subject_type.as_deref().ok_or("豆瓣候选身份无效")?;
    if original.source_id != DOUBAN.id || !accepts(&original.category, kind) || !valid_id(&original.external_id) {
        return Err("豆瓣候选身份无效".into());
    }
    Ok(Url::parse(&format!("https://m.douban.com/rexxar/api/v2/{kind}/{}", original.external_id)).unwrap())
}

pub(super) fn parse_detail(value: &Value, original: &Card) -> Result<Card, String> {
    let page = original.search_page.as_ref().ok_or("缺少搜索页面，请重新搜索")?;
    text(&value["type"]).filter(|kind| Some(*kind) == original.subject_type.as_deref())
        .and_then(|kind| card_from(value, &original.category, kind, page))
        .filter(|detail| detail.source_id == original.source_id && detail.external_id == original.external_id && detail.source_ref == original.source_ref)
        .ok_or_else(|| "豆瓣详情身份与搜索卡片不符".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn page() -> Url { Url::parse("https://m.douban.com/search/?query=A&type=book").unwrap() }

    #[test]
    fn filtered_rows_and_duplicates_advance_by_raw_count() {
        let book = json!({"target_type":"book", "target":{"id":"42","title":"第一版","cover_url":"https://img3.doubanio.com/cover.jpg"}});
        let result = page_from(&json!({"items":[book,book,{"target_type":"tv","target":{"id":"1","title":"第一季"}},{"target_type":"book","target":{"id":"../42","title":"错误"}}],"total":25}), "book", 20, &page()).unwrap();
        assert_eq!((result.cards.len(), result.skipped, result.next), (1, 2, Some(24)));
        assert_eq!(result.cards[0].source_ref, "douban:book:42");
        assert!(result.cards[0].has_cover);
        assert!(page_from(&json!({"items":[],"total":0,"banned":"拒绝"}), "book", 0, &page()).is_err());
    }

    #[test]
    fn malformed_nonempty_pages_report_format_failure() {
        let list = json!({"items":[{"target_type":"book","target":{}},null], "total":2});
        assert!(page_from(&list, "book", 0, &page()).is_err());
        let empty = page_from(&json!({"items":[],"total":0}), "book", 0, &page()).unwrap();
        assert!(empty.cards.is_empty());
        assert_eq!(empty.next, None);
    }

    #[test]
    fn detail_lookup_retains_the_source_id_spelling() {
        let items = ["0042", "0000", "", "bad"].map(|id| json!({"target_type":"movie", "target":{"id":id, "title":"电影"}}));
        let page = page_from(&json!({"items":items,"total":4}), "screen", 0, &page()).unwrap();
        assert_eq!((page.cards.len(), page.skipped), (1, 3));
        assert_eq!(detail_url(&page.cards[0]).unwrap().path(), "/rexxar/api/v2/movie/0042");
    }

    #[test]
    fn denied_details_have_a_source_error_before_identity_matching() {
        assert_eq!(check_access(&json!({"code":1287,"msg":"invalid_request"})), Err("豆瓣暂不可用".into()));
        assert_eq!(check_access(&json!({"banned":"访问受限"})), Err("豆瓣暂不可用".into()));
        assert_eq!(check_access(&json!({"id":"42","type":"book"})), Ok(()));
    }

    #[test]
    fn details_require_same_subject_and_preserve_string_identifiers() {
        let book = json!({"id":"42", "title":"第一版", "type":"book", "author":["甲","乙"], "edition":"第二版", "press":["A出版社"], "isbn":"0-8044-2957-X", "pic":{"normal":"https://other.invalid/image"}});
        let list = json!({"items":[{"target_type":"book","target":{"id":"42","title":"第一版"}}], "total":1});
        let original = page_from(&list, "book", 0, &page()).unwrap().cards.pop().unwrap();
        let detail = parse_detail(&book, &original).unwrap();
        assert!(!detail.has_cover);
        for (label, value) in [("ISBN", "0-8044-2957-X"),("作者", "甲、乙"),("版次", "第二版"),("出版社", "A出版社")] {
            assert!(detail.facts.iter().any(|fact| fact.label == label && fact.value == value));
        }
        for (field,value) in [("id", json!("43")), ("type", json!("movie"))] {
            let mut conflicting = book.clone();
            conflicting[field] = value;
            assert!(parse_detail(&conflicting, &original).is_err());
        }
    }

    #[test]
    fn movie_and_tv_details_remain_distinct_within_screen() {
        let subject = json!({"id":"1393859", "title":"第一季", "uri":"douban://douban.com/tv/1393859"});
        let list = json!({"items":[{"target_type":"tv","target":subject}], "total":1});
        let original = page_from(&list, "screen", 0, &page()).unwrap().cards.pop().unwrap();
        assert_eq!(detail_url(&original).unwrap().path(), "/rexxar/api/v2/tv/1393859");
        let detail = json!({"id":"1393859","title":"第一季","type":"tv","year":"1994","directors":[{"name":"甲"}],"episodes_count":24});
        let mapped = parse_detail(&detail, &original).unwrap();
        assert!(mapped.facts.iter().any(|fact| fact.label == "集数" && fact.value == "24"));
        assert!(mapped.facts.iter().any(|fact| fact.label == "年份" && fact.value == "1994"));
        assert!(!mapped.facts.iter().any(|fact| fact.label == "季数"));
        let mut wrong = detail;
        wrong["type"] = json!("movie");
        assert!(parse_detail(&wrong, &original).is_err());
    }

    #[test]
    #[ignore = "uses the public Douban mobile site over the direct Windows route"]
    fn live_douban_targets() {
        let mut failures = Vec::new();
        for (category, query, id) in [("book","三体","2567698"), ("screen","老友记","1393859")] {
            let result = (|| -> Result<(), String> {
                let first = search(category, query, 0, Proxy::Direct).map_err(|error| format!("搜索首页 {error}"))?;
                let original = first.cards.iter().find(|card| card.external_id == id).ok_or("首页未命中样本")?;
                let offset = first.next.ok_or("没有下一页")?;
                let second = search(category, query, offset, Proxy::Direct).map_err(|error| format!("搜索第二页 {error}"))?;
                if !second.cards.iter().any(|new| first.cards.iter().all(|old| new.external_id != old.external_id)) {
                    return Err("第二页没有新条目".into());
                }
                let value = super::super::read_detail(original, Proxy::Direct).map_err(|error| format!("详情 {error}"))?;
                let detail = parse_detail(&value, original)?;
                let (label, expected) = if category == "book" { ("出版社", "重庆出版社") } else { ("集数", "24") };
                if !detail.facts.iter().any(|fact| fact.label == label && fact.value == expected) { return Err(format!("缺少详情字段 {label}")); }
                super::super::Cache::default().cover(&detail, Proxy::Direct).map_err(|error| format!("封面 {error}"))?;
                println!("{category} {id} 首页 {} 项、第二页 {} 项，详情与封面通过", first.cards.len(), second.cards.len());
                Ok(())
            })();
            if let Err(error) = result { failures.push(format!("{category} {id} {error}")); }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }
}
