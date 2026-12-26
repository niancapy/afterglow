use super::*;

fn text(v: &Value) -> Option<&str> {
    v.as_str().map(str::trim).filter(|s| !s.is_empty())
}

fn echoes_key(value: &Value, key: &str) -> bool {
    match value {
        Value::String(s) => s.contains(key),
        Value::Array(items) => items.iter().any(|item| echoes_key(item, key)),
        Value::Object(fields) => fields.values().any(|v| echoes_key(v, key)),
        _ => false,
    }
}

fn gateway(
    fetch: &mut Fetch,
    key: &str,
    api: &str,
    id: Option<&str>,
    batch: &mut Batch,
) -> Result<Value> {
    let mut body = json!({"api_name":api,"skill_version":"1.0.7"});
    if let Some(id) = id {
        body["bookId"] = id.into();
    }
    let bytes = fetch.request(Remote::Gateway(key, body))?;
    let value: Value = serde_json::from_slice(&bytes).map_err(|_| "微信读书返回格式异常")?;
    if let Some(code) = value.get("errcode") {
        let code = code.as_i64().ok_or("微信读书业务码格式异常")?;
        if code != 0 {
            return Err(format!("微信读书请求失败（业务码 {code}）"));
        }
    }
    if !value.is_object() || echoes_key(&value, key) {
        return Err("微信读书返回内容无效".into());
    }
    if id.is_some() && value["bookId"].as_str() != id {
        return Err("微信读书返回的图书标识不一致".into());
    }
    if !value["upgrade_info"].is_null() && !batch.warnings.iter().any(|w| w.contains("Skill")) {
        batch.warnings.push("微信读书 Skill 有新版本".into());
    }
    Ok(value)
}

fn millis(v: &Value) -> Option<i64> {
    v.as_i64()
        .filter(|s| (1..253402271999).contains(s))
        .map(|s| s * 1000)
}

fn reading(book: &Value, progress: &Value) -> Result<Reading> {
    let pct = progress["progress"]
        .as_u64()
        .filter(|n| *n <= 100)
        .map(|p| p as u8);
    let marked = book["finishReading"] == 1 || book["finishReading"] == true;
    let finish = millis(&progress["finishTime"]);
    let last = millis(&progress["updateTime"]).or_else(|| millis(&book["readUpdateTime"]));
    match pct {
        Some(100) if finish.is_some() => Ok(Reading::Progress(100, finish)),
        Some(100) if marked => Ok(Reading::Finished),
        None if marked && progress["progress"].is_null() => Ok(Reading::Finished),
        Some(0..=99) if marked || finish.is_some() => Err("读完标记与进度矛盾".into()),
        Some(0) if progress["isStartReading"] == true || progress["isStartReading"] == 1 => {
            Ok(Reading::Progress(0, None))
        }
        Some(0) => Ok(Reading::Wanted),
        Some(p @ 1..=99) if last.is_some() => Ok(Reading::Progress(p, last)),
        _ => Err("阅读进度或时间缺失，已略过该书".into()),
    }
}

fn work(book: &Value, info: &Value, state: Reading) -> Work {
    let field = |k: &str| text(&info[k]).or_else(|| text(&book[k]));
    let mut facts = Vec::new();
    for (key, label) in [
        ("author", "作者"),
        ("publisher", "出版社"),
        ("isbn", "ISBN"),
        ("category", "分类"),
        ("publishTime", "出版时间"),
        ("translator", "译者"),
        ("wordCount", "字数"),
    ] {
        if let Some(value) = field(key)
            .map(str::to_owned)
            .or_else(|| info[key].as_u64().map(|n| n.to_string()))
        {
            facts.push(json!({"label":label,"value":value}));
        }
    }
    Work {
        category: "book",
        id: book["bookId"].as_str().unwrap().into(),
        title: text(&book["title"]).unwrap().into(),
        subtitle: [field("author"), field("publisher")]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · "),
        facts,
        summary: field("intro").unwrap_or_default().into(),
        marked_on: None,
        state,
    }
}

pub(super) fn fetch(fetch: &mut Fetch, key: &str, include_private: bool) -> Result<Batch> {
    let mut batch = Batch::default();
    fetch.progress("shelf", 0, None, &batch)?;
    let shelf = gateway(fetch, key, "/shelf/sync", None, &mut batch)?;
    let books = shelf["books"].as_array().ok_or("微信读书书架格式异常")?;
    let albums = shelf["albums"].as_array().map_or(0, Vec::len);
    let mp = usize::from(shelf["mp"].as_object().is_some_and(|v| !v.is_empty()));
    if albums + mp > 0 {
        batch.skipped += albums + mp;
        batch
            .warnings
            .push(format!("已略过 {albums} 个专辑和 {mp} 个文章收藏入口"));
    }
    if shelf["bookCount"]
        .as_u64()
        .is_some_and(|n| n != books.len() as u64)
    {
        batch.partial = true;
        batch.warnings.push("书架返回数量与声明数量不符".into());
    }
    let mut seen = HashSet::new();
    let mut selected = Vec::new();
    let mut private = 0;
    for book in books {
        if !include_private && book["secret"] != 0 && book["secret"] != false {
            private += 1;
            continue;
        }
        let Some(id) = book["bookId"].as_str().filter(|s| {
            s.bytes().all(|c| c.is_ascii_digit())
                && s.bytes().any(|c| c != b'0')
                && text(&book["title"]).is_some()
        }) else {
            batch.skipped += 1;
            continue;
        };
        if !seen.insert(id) {
            batch.duplicates += 1;
            continue;
        }
        selected.push((id, book));
    }
    if batch.skipped > albums + mp {
        batch.warnings.push(format!(
            "已略过 {} 条无有效书目或标识的记录",
            batch.skipped - albums - mp
        ));
    }
    if private > 0 {
        batch.skipped += private;
        batch
            .warnings
            .push(format!("已略过 {private} 本私密或隐私状态未知的书"));
    }
    let total = Some(selected.len());
    for (i, (id, book)) in selected.into_iter().enumerate() {
        fetch.progress("progress", i, total, &batch)?;
        let progress = match gateway(fetch, key, "/book/getprogress", Some(id), &mut batch) {
            Ok(value) => value,
            Err(e) => {
                batch.stop(e)?;
                break;
            }
        };
        let state = match reading(book, &progress["book"]) {
            Ok(state) => state,
            Err(reason) => {
                batch.skipped += 1;
                batch.partial = true;
                batch.warnings.push(format!("第 {} 本书：{reason}", i + 1));
                continue;
            }
        };
        if matches!(state, Reading::Finished) {
            batch
                .warnings
                .push(format!("第 {} 本书仅有读完标记，完成日期未知", i + 1));
        }
        let mut info = Value::Null;
        if ["publisher", "intro", "author"]
            .iter()
            .any(|k| text(&book[*k]).is_none())
        {
            fetch.progress("details", i, total, &batch)?;
            match gateway(fetch, key, "/book/info", Some(id), &mut batch) {
                Ok(details) => info = details,
                Err(e) => {
                    batch.works.push(work(book, &info, state));
                    batch.stop(e)?;
                    break;
                }
            }
        }
        batch.works.push(work(book, &info, state));
    }
    Ok(batch)
}
