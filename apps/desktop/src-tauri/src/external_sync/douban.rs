use super::*;
use crate::csv_io::day_ms;
use tauri::Url;

#[derive(Deserialize, Hash, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Scope {
    category: String,
    action: String,
}

impl Scope {
    fn kind(&self) -> Result<&'static str> {
        match self.category.as_str() {
            "book" => Ok("book"),
            "screen" => Ok("screen"),
            "game" => Ok("game"),
            _ => Err("豆瓣分类无效".into()),
        }
    }
    fn state(&self) -> Result<Reading> {
        match self.action.as_str() {
            "wish" => Ok(Reading::Wanted),
            "do" => Ok(Reading::Active),
            "collect" => Ok(Reading::Finished),
            _ => Err("豆瓣范围无效".into()),
        }
    }
}

// 唯一构造入口。分页链接仅提供 start，绝不直接发送远端提供的 URL。
pub(crate) struct Page(Url);

impl Page {
    pub(crate) fn url(&self) -> &Url {
        &self.0
    }
    fn new(user: &str, scope: Option<&Scope>, start: u32) -> Result<Self> {
        if !(1..=64).contains(&user.len())
            || matches!(user, "." | "..")
            || !user
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b))
        {
            return Err("请输入有效的豆瓣 ID".into());
        }
        let mut raw = if let Some(scope) = scope {
            scope.state()?;
            match scope.kind()? {
                "game" => format!(
                    "https://www.douban.com/people/{user}/games?action={}",
                    scope.action
                ),
                kind => format!(
                    "https://{}.douban.com/people/{user}/{}",
                    if kind == "book" { "book" } else { "movie" },
                    scope.action
                ),
            }
        } else {
            format!("https://www.douban.com/feed/people/{user}/interests")
        };
        if start != 0 && scope.is_some() {
            raw.push_str(&format!(
                "{}start={start}",
                if raw.contains('?') { '&' } else { '?' }
            ));
        }
        Ok(Self(Url::parse(&raw).map_err(|_| "豆瓣地址无效")?))
    }

    fn next(&self, href: &str, user: &str, scope: &Scope, previous: u32) -> Result<u32> {
        let error = "豆瓣下一页地址无效，已停止翻页";
        let url = self.0.join(href).map_err(|_| error)?;
        let start = url
            .query_pairs()
            .find(|(key, _)| key == "start")
            .and_then(|(_, n)| n.parse::<u32>().ok())
            .ok_or(error)?;
        if start <= previous || url != Self::new(user, Some(scope), start)?.0 {
            return Err(error.into());
        }
        Ok(start)
    }
}

fn entities(text: &str) -> String {
    let mut result = String::new();
    let mut parts = text.split('&');
    result.push_str(parts.next().unwrap());
    for part in parts {
        let decoded = part.split_once(';').and_then(|(code, rest)| {
            let ch = match code {
                "amp" => '&',
                "quot" => '"',
                "lt" => '<',
                "gt" => '>',
                "nbsp" => ' ',
                "apos" => '\'',
                _ => {
                    let n = if let Some(hex) = code.strip_prefix("#x") {
                        u32::from_str_radix(hex, 16).ok()?
                    } else {
                        code.strip_prefix('#')?.parse().ok()?
                    };
                    char::from_u32(n).filter(|ch| !ch.is_control())?
                }
            };
            Some((ch, rest))
        });
        if let Some((ch, rest)) = decoded {
            result.push(ch);
            result.push_str(rest);
        } else {
            result.push('&');
            result.push_str(part);
        }
    }
    result
}

fn attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let mut rest = tag.split_once(char::is_whitespace)?.1;
    while !rest.is_empty() {
        let (key, value) = rest.trim_start().split_once('=')?;
        let value = value.trim_start();
        let quote = value.chars().next()?;
        let (raw, tail) = if matches!(quote, '\'' | '"') {
            value[1..].split_once(quote)?
        } else {
            value.split_once(char::is_whitespace).unwrap_or((value, ""))
        };
        if key.trim_end() == name {
            return Some(raw);
        }
        rest = tail;
    }
    None
}

fn subject(url: &Url) -> Option<(&'static str, String)> {
    if url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
    {
        return None;
    }
    let (kind, prefix) = match url.host_str()? {
        "book.douban.com" => ("book", "/subject/"),
        "movie.douban.com" => ("screen", "/subject/"),
        "www.douban.com" => ("game", "/game/"),
        _ => return None,
    };
    let id = url.path().strip_prefix(prefix)?.trim_end_matches('/');
    (!id.is_empty() && id.bytes().all(|c| c.is_ascii_digit()) && id.bytes().any(|c| c != b'0'))
        .then(|| (kind, id.into()))
}

fn work(
    category: &'static str,
    id: String,
    title: String,
    marked_on: Option<String>,
    state: Reading,
) -> Work {
    Work {
        category,
        id,
        title,
        marked_on,
        state,
        summary: String::new(),
        facts: vec![],
        subtitle: String::new(),
    }
}

fn marked(text: &str) -> Option<String> {
    let day = text.trim().get(..10)?;
    day_ms(day).map(|_| day.to_owned())
}

fn page_rows(html: &str, page: &Page, scope: &Scope) -> Result<(Vec<Work>, Option<String>)> {
    let kind = scope.kind()?;
    let state = scope.state()?;
    let mut rows: Vec<Work> = Vec::new();
    let mut current = None;
    let mut in_item = false;
    let mut next = None;
    let mut in_next = false;
    let mut in_date = false;
    let mut anchor = None;
    let mut title = String::new();
    let mut in_script = false;
    let mut partial = false;
    let game_info = kind == "game" && html.contains("game-info");
    for chunk in html.split('<').skip(1) {
        let Some((tag, text)) = chunk.split_once('>') else {
            continue;
        };
        let tag_name = tag.split_whitespace().next().unwrap_or_default();
        match tag_name {
            "script" | "style" => {
                in_script = true;
                continue;
            }
            "/script" | "/style" => {
                in_script = false;
                continue;
            }
            _ if in_script => continue,
            _ => {}
        }
        let class =
            |s: &str| attr(tag, "class").is_some_and(|v| v.split_whitespace().any(|c| c == s));
        if (game_info && class("game-info"))
            || (!game_info && (class("item") || class("subject-item") || class("grid-item")))
        {
            if in_item && current.is_none() {
                partial = true;
            }
            in_item = true;
            current = None;
        }
        if class("next") {
            in_next = true;
        }
        if tag_name == "/span" {
            in_next = false;
            in_date = false;
        }
        if tag_name == "a"
            && let Some(href) = attr(tag, "href")
        {
            let href = entities(href);
            if in_next
                || attr(tag, "rel") == Some("next")
                || text.trim().starts_with("后页")
                || text.trim().starts_with("下一页")
            {
                next = Some(href);
                in_next = false;
            } else if in_item
                && current.is_none()
                && let Some((category, id)) = page.0.join(&href).ok().as_ref().and_then(subject)
                && category == kind
            {
                anchor = Some((id, attr(tag, "title")));
                title.clear();
            }
        }
        if tag_name == "/a"
            && let Some((id, hint)) = anchor.take()
        {
            let title = if title.trim().is_empty() {
                hint.unwrap_or_default().trim()
            } else {
                title.trim()
            };
            if !title.is_empty() {
                current = Some(rows.len());
                rows.push(work(kind, id, entities(title), None, state));
            }
        }
        if anchor.is_some() {
            title.push_str(text);
        }
        if class("date") || class("game-date") {
            in_date = true;
        }
        if in_date
            && let Some(i) = current
            && let Some(day) = marked(text)
        {
            rows[i].marked_on = Some(day);
            in_date = false;
        }
    }
    if rows.is_empty()
        && !["还没有", "暂无收藏", "没有符合条件", "(0)", "（0）"]
            .iter()
            .any(|s| html.contains(s))
    {
        return Err("豆瓣页面结构已变化，无法确认剩余记录".into());
    }
    if partial || (in_item && current.is_none()) {
        next = Some(String::new());
    }
    Ok((rows, next))
}

fn element<'a>(item: &'a str, name: &str) -> Option<&'a str> {
    let value = item
        .split_once(&format!("<{name}>"))?
        .1
        .split_once(&format!("</{name}>"))?
        .0
        .trim();
    Some(
        value
            .strip_prefix("<![CDATA[")
            .and_then(|v| v.strip_suffix("]]>"))
            .unwrap_or(value)
            .trim(),
    )
}

fn feed_date(raw: &str) -> Option<String> {
    if let Some(date) = marked(raw) {
        return Some(date);
    }
    let parts = raw.split_whitespace().collect::<Vec<_>>();
    let [_, day, month, year, _, "+0800"] = parts.as_slice() else {
        return None;
    };
    let month = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ]
    .iter()
    .position(|s| s == month)?
        + 1;
    marked(&format!("{year}-{month:02}-{day:0>2}"))
}

fn feed_row(item: &str) -> Option<Work> {
    let link = Url::parse(&entities(element(item, "link")?)).ok()?;
    let (kind, id) = subject(&link)?;
    let title = entities(element(item, "title")?);
    let actions = match kind {
        "book" => ["想读", "在读", "读过"],
        "screen" => ["想看", "在看", "看过"],
        _ => ["想玩", "在玩", "玩过"],
    };
    let (state, title) = actions
        .into_iter()
        .zip([Reading::Wanted, Reading::Active, Reading::Finished])
        .find_map(|(action, state)| title.strip_prefix(action).map(|t| (state, t.trim())))?;
    let title = title
        .strip_prefix('《')
        .and_then(|s| s.strip_suffix('》'))
        .unwrap_or(title);
    if title.is_empty() {
        return None;
    }
    Some(work(
        kind,
        id,
        title.into(),
        element(item, "pubDate").and_then(feed_date),
        state,
    ))
}

fn access(body: &str) -> Result<()> {
    if [
        "<title>登录",
        "<title>豆瓣登录",
        "<title>豆瓣 - 登录",
        "<title>豆瓣安全验证",
        "<title>安全验证",
        "人机验证",
        "请输入验证码",
        "id=\"captcha",
        "id='captcha",
        "name=\"captcha",
        "name='captcha",
        "id=\"login-form",
        "id='login-form",
        "豆瓣访问异常",
        "异常请求",
        "访问受限",
        "<title>账号登录",
        "<title>登录 - 豆瓣",
        "<title>豆瓣 - 安全验证",
        "请先登录",
    ]
    .iter()
    .any(|marker| body.contains(marker))
    {
        return Err(RESTRICTED.into());
    }
    Ok(())
}

pub(super) fn fetch(
    fetch: &mut Fetch,
    user: &str,
    scopes: Vec<Scope>,
    include_feed: bool,
) -> Result<Batch> {
    if scopes.len() > 9
        || scopes.iter().collect::<HashSet<_>>().len() != scopes.len()
        || scopes.is_empty() && !include_feed
    {
        return Err("请选择有效且不重复的豆瓣收藏范围".into());
    }
    let feed = Page::new(user, None, 0)?;
    for scope in &scopes {
        scope.kind()?;
        scope.state()?;
    }
    let mut batch = Batch::default();
    let mut seen = HashSet::new();
    let mut pages = 0;
    let mut add = |batch: &mut Batch, work: Work| {
        if seen.insert((work.category, work.id.clone())) {
            batch.works.push(work);
        } else {
            batch.duplicates += 1;
        }
    };
    let result = (|| -> Result<()> {
        for scope in &scopes {
            let mut start = 0;
            let mut signatures = HashSet::new();
            for number in 0..100 {
                if pages + usize::from(include_feed) >= 200 {
                    return Err("已达到豆瓣总页数上限".into());
                }
                let page = Page::new(user, Some(scope), start)?;
                fetch.progress("pages", pages, None, &batch)?;
                let html = String::from_utf8(fetch.request(Remote::Public(&page))?)
                    .map_err(|_| "豆瓣页面编码异常")?;
                access(&html)?;
                let (rows, next) = page_rows(&html, &page, scope)?;
                if !signatures.insert(rows.iter().map(|w| w.id.clone()).collect::<Vec<_>>()) {
                    return Err("豆瓣页面重复，已停止翻页".into());
                }
                pages += 1;
                for work in rows {
                    add(&mut batch, work);
                }
                let Some(href) = next else { break };
                if href.is_empty() {
                    return Err("豆瓣部分条目结构异常，已停止翻页".into());
                }
                if number == 99 {
                    return Err("已达到豆瓣单个范围页数上限".into());
                }
                start = page.next(&href, user, scope, start)?;
            }
        }
        if include_feed {
            fetch.progress("pages", pages, None, &batch)?;
            let xml = String::from_utf8(fetch.request(Remote::Public(&feed))?)
                .map_err(|_| "豆瓣动态编码异常")?;
            access(&xml)?;
            if xml.contains("<!DOCTYPE")
                || xml.contains("<!ENTITY")
                || !xml.contains("<channel>")
                || !xml.contains("</rss>")
            {
                return Err("豆瓣动态格式异常".into());
            }
            for part in xml.split("<item>").skip(1) {
                let item = part.split_once("</item>").ok_or("豆瓣动态条目不完整")?.0;
                if let Some(work) = feed_row(item) {
                    add(&mut batch, work);
                } else {
                    batch.skipped += 1;
                }
            }
            if batch.skipped > 0 {
                batch.warnings.push(format!(
                    "已略过 {} 条无法确认作品或标记状态的动态",
                    batch.skipped
                ));
            }
        }
        Ok(())
    })();
    if let Err(e) = result {
        batch.stop(e)?;
    }
    Ok(batch)
}
