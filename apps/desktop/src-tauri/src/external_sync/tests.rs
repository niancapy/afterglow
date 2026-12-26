use super::*;
use std::cell::RefCell;
use tiny_http::{Header, Response, Server};

const KEY: &str = "wrk-example";

fn wechat() -> Request {
    Request::Weread {
        include_private: false,
    }
}
fn douban(scopes: Value, feed: bool) -> Request {
    serde_json::from_value(
        json!({"kind":"douban","userId":"abc-1.2","scopes":scopes,"includeFeed":feed}),
    )
    .unwrap()
}
fn books() -> Value {
    json!({"books":[{"bookId":"1","title":"甲","secret":0,"author":"张","publisher":"出版社","intro":"简介"},
        {"bookId":"2","title":"乙","secret":0,"readUpdateTime":1729000000,"author":"王","publisher":"出版社","intro":"简介"},
        {"bookId":"3","title":"丙","secret":0,"author":"宋","publisher":"出版社","intro":"简介"},
        {"bookId":"4","title":"丁","secret":0},
        {"bookId":"5","title":"私密","secret":1},{"bookId":"6","title":"未知"}],"albums":[{}],"mp":{"entry":1}})
}

fn progress(id: &str, pct: u8) -> Value {
    json!({"bookId":id,"book":{"progress":pct,"updateTime":1729000000,"finishTime":if pct==100{1729000000}else{0}}})
}

fn game(id: &str, next: &str) -> String {
    format!(
        r#"<div class="game-info"><div class="game-title"><a href="/game/{id}/">游戏 &amp; {id}</a></div><span class="date">2025-01-02</span></div>{next}"#
    )
}
const NEXT: &str = r#"<span class="next"><a href="?action=wish&amp;start=15">后页</a></span>"#;

fn apply(
    pending: &ExternalImportPending,
    settings: &SettingsFile,
    preview: &Value,
    accept: bool,
) -> Result<Value> {
    pending.confirm(
        "main",
        preview["token"].as_str().unwrap(),
        accept,
        vec![],
        &settings.library(),
        settings,
        &|_| Ok(()),
    )
}

#[test]
fn transport_is_fixed_direct_bounded_and_refuses_redirects_and_error_echo() {
    let server = Server::http("127.0.0.1:0").unwrap();
    let base = format!("http://{}/api/agent/gateway", server.server_addr());
    let statuses = [301, 302, 303, 307, 308, 401, 403, 429, 200];
    let handle = std::thread::spawn(move || {
        for status in statuses {
            let mut r = server
                .recv_timeout(Duration::from_secs(5))
                .unwrap()
                .unwrap();
            assert_eq!(r.url(), "/api/agent/gateway");
            assert_eq!(r.method().as_str(), "POST");
            for (name, value) in [
                ("Authorization", "Bearer wrk-example"),
                ("Content-Type", "application/json"),
                ("Accept", "application/json"),
            ] {
                assert!(
                    r.headers()
                        .iter()
                        .any(|h| h.field.equiv(name) && h.value.as_str() == value)
                );
            }
            let body: Value = serde_json::from_reader(r.as_reader()).unwrap();
            assert_eq!(
                body,
                json!({"api_name":"/shelf/sync","skill_version":"1.0.7"})
            );
            let data = if status == 200 {
                "x".repeat(2 * 1024 * 1024 + 1)
            } else {
                KEY.to_owned()
            };
            let response = Response::from_string(data)
                .with_status_code(status)
                .with_header(Header::from_bytes("Location", "/never").unwrap())
                .with_header(Header::from_bytes("Retry-After", "42").unwrap());
            // The client can close the stream as soon as the size budget is exhausted.
            if let Err(e) = r.respond(response) {
                assert_eq!(status, 200, "{e}");
            }
        }
    });
    let client = Remote::client().unwrap();
    let remote = Remote::Gateway(
        KEY,
        json!({"api_name":"/shelf/sync","skill_version":"1.0.7"}),
    );
    for status in statuses {
        let mut req = remote.request(&client).unwrap();
        assert_eq!(
            req.url().as_str(),
            "https://i.weread.qq.com/api/agent/gateway"
        );
        *req.url_mut() = base.parse().unwrap();
        let error = remote
            .read(
                client.execute(req).unwrap(),
                Instant::now() + Duration::from_secs(20),
            )
            .unwrap_err();
        assert!(!error.contains(KEY));
        if status == 429 {
            assert!(error.contains("42 秒"));
        }
        if status == 200 {
            assert!(error.contains("大小限制"));
        }
        if status < 400 && status >= 300 {
            assert!(error.contains("重定向"));
        }
    }
    handle.join().unwrap();
}

#[test]
fn weread_private_filter_percentage_and_monotone_reimport() {
    secret_store::save_weread_key(KEY).unwrap();
    let root = tempfile::tempdir().unwrap();
    let settings = SettingsFile::sync_fixture(root.path());
    let pending = ExternalImportPending::default();
    let events = RefCell::new(Vec::new());
    let preview = |pct: u8| {
        let mut calls = 0;
        let response = pending
            .preview(
                "main",
                "job".into(),
                wechat(),
                &settings.library(),
                &mut |remote| {
                    let Remote::Gateway(key, body) = remote else {
                        panic!()
                    };
                    assert!(key == KEY);
                    assert_eq!(body["skill_version"], "1.0.7");
                    calls += 1;
                    let value = match body["api_name"].as_str().unwrap() {
                        "/shelf/sync" => books(),
                        "/book/getprogress" => match body["bookId"].as_str().unwrap() {
                            "1" => progress("1", 0),
                            "2" => json!({"bookId":"2","book":{"progress":1}}),
                            "3" => progress("3", pct),
                            "4" => progress("4", 100),
                            _ => panic!(),
                        },
                        "/book/info" => {
                            assert_eq!(body["bookId"], "4");
                            json!({"bookId":"4","publisher":"出版","intro":"补齐"})
                        }
                        _ => panic!(),
                    };
                    Ok(value.to_string().into_bytes())
                },
                &|value| {
                    events.borrow_mut().push(value);
                    Ok(())
                },
                Duration::ZERO,
            )
            .unwrap();
        assert_eq!(calls, 6);
        response
    };
    let first = preview(45);
    assert_eq!(first["counts"]["added"], 4);
    assert_eq!(first["counts"]["skipped"], 4);
    assert_eq!(first["rows"][0]["after"], "wanted");
    assert_eq!(first["rows"][1]["afterPercent"], 1);
    assert_eq!(first["rows"][2]["afterPercent"], 45);
    assert_eq!(first["rows"][3]["afterPercent"], 100);
    assert_eq!(first["rows"][3]["after"], "completed");
    assert_eq!(first["rows"][3]["sourceRef"], "weread:book:4");
    assert!(!first.to_string().contains(KEY));
    assert!(
        events
            .borrow()
            .windows(2)
            .all(|w| w[0]["seq"].as_u64() < w[1]["seq"].as_u64())
    );
    assert_eq!(
        apply(&pending, &settings, &first, false).unwrap()["added"],
        4
    );
    let before = settings.library().export_sync().unwrap();
    let regression = preview(1);
    assert_eq!(regression["rows"][2]["defaultDecision"], "skip");
    assert_eq!(
        apply(&pending, &settings, &regression, false).unwrap()["updated"],
        0
    );
    assert_eq!(settings.library().export_sync().unwrap(), before);
    assert_eq!(
        apply(&pending, &settings, &preview(60), false).unwrap()["updated"],
        1
    );
    let again = preview(60);
    assert_eq!(again["counts"]["unchanged"], 4);
    assert_eq!(
        apply(&pending, &settings, &again, false).unwrap()["updated"],
        0
    );
    assert!(apply(&pending, &settings, &again, false).is_err());
}

#[test]
fn private_opt_in_unknown_finish_and_frozen_library_are_respected() {
    secret_store::save_weread_key(KEY).unwrap();
    let root = tempfile::tempdir().unwrap();
    let settings = SettingsFile::sync_fixture(root.path());
    let library = settings.library();
    let pending = ExternalImportPending::default();
    let request = serde_json::from_value(json!({"kind":"weread","includePrivate":true})).unwrap();
    let p=pending.preview("main","private".into(),request,&library,&mut |remote|{
        let Remote::Gateway(_,body)=remote else{panic!()};
        let response=match body["api_name"].as_str().unwrap(){
            "/shelf/sync"=>json!({"books":[{"bookId":"01","title":"书","secret":1,"finishReading":1,"publisher":"出版社","author":"作者","intro":"简介"}]}),
            "/book/getprogress"=>json!({"bookId":"01","book":{"progress":100}}),
            _=>panic!(),
        };
        Ok(response.to_string().into_bytes())
    },&|_|Ok(()),Duration::ZERO).unwrap();
    assert_eq!(p["rows"][0]["sourceRef"], "weread:book:01");
    assert_eq!(p["rows"][0]["after"], "completed");
    assert_eq!(p["rows"][0]["afterPercent"], Value::Null);
    assert!(p["warnings"][0].as_str().unwrap().contains("日期未知"));
    let token = p["token"].as_str().unwrap();
    assert_eq!(
        pending
            .confirm("other", token, false, vec![], &library, &settings, &|_| Ok(
                ()
            ))
            .unwrap_err(),
        EXPIRED
    );
    library
        .write(None, |db| {
            let id = afterglow_store::collect_manual_wanted(db, "request", "book", "本地")?;
            Ok((id, ()))
        })
        .unwrap();
    assert!(
        apply(&pending, &settings, &p, false)
            .unwrap_err()
            .contains("改变")
    );
    assert_eq!(library.export_sync().unwrap().work_count(), 1);
}

#[test]
fn partial_auth_rate_limit_business_failure_cancellation_and_revision_are_bound() {
    secret_store::save_weread_key(KEY).unwrap();
    let root = tempfile::tempdir().unwrap();
    let settings = SettingsFile::sync_fixture(root.path());
    let pending = ExternalImportPending::default();
    let preview = |status| {
        let mut calls = 0;
        let preview = pending
            .preview(
                "main",
                "job".into(),
                wechat(),
                &settings.library(),
                &mut |_| {
                    calls += 1;
                    let value = match calls {
                        1 => books(),
                        2 => progress("1", 45),
                        3 if status == 0 => json!({"errcode":42,"errmsg":KEY}),
                        3 => return Err(format!("HTTP {status}")),
                        _ => panic!(),
                    };
                    Ok(value.to_string().into_bytes())
                },
                &|_| Ok(()),
                Duration::ZERO,
            )
            .unwrap();
        assert_eq!(calls, 3);
        assert_eq!(preview["partial"], true);
        assert_eq!(preview["rows"].as_array().unwrap().len(), 1);
        assert!(!preview.to_string().contains(KEY));
        preview
    };
    for status in [401, 403, 429, 0] {
        let p = preview(status);
        if status == 0 {
            assert_eq!(
                p["warnings"].as_array().unwrap().last().unwrap(),
                "微信读书请求失败（业务码 42）"
            );
        }
        assert!(apply(&pending, &settings, &p, false).is_err());
        assert_eq!(pending.cancel("other", "job").unwrap(), "idle");
        assert_eq!(pending.cancel("main", "job").unwrap(), "cancelled");
        assert!(apply(&pending, &settings, &p, true).is_err());
    }
    let p = preview(429);
    secret_store::save_weread_key(KEY).unwrap();
    assert!(apply(&pending, &settings, &p, true).is_err());
    let p = preview(401);
    pending.change_key(secret_store::clear_weread_key).unwrap();
    assert!(apply(&pending, &settings, &p, true).is_err());
    secret_store::save_weread_key(KEY).unwrap();
    let error = pending
        .preview(
            "main",
            "job".into(),
            wechat(),
            &settings.library(),
            &mut |_| {
                assert_eq!(pending.cancel("main", "job").unwrap(), "stopping");
                Ok(books().to_string().into_bytes())
            },
            &|_| Ok(()),
            Duration::ZERO,
        )
        .unwrap_err();
    assert_eq!(error, CANCELLED);
    assert_eq!(settings.library().export_sync().unwrap().work_count(), 0);
}

#[test]
fn douban_pages_feed_dedupe_marks_and_noop() {
    let root = tempfile::tempdir().unwrap();
    let settings = SettingsFile::sync_fixture(root.path());
    let pending = ExternalImportPending::default();
    let client = Remote::client().unwrap();
    let mut config: Value =
        serde_json::from_str(include_str!("../../../default-settings.json")).unwrap();
    config["sourceEnabled"]["douban"] = false.into();
    let disabled = serde_json::from_value(config).unwrap();
    let preview = || {
        let mut calls = 0;
        let request = douban(
            json!([{"category":"game","action":"wish"},{"category":"book","action":"do"},{"category":"screen","action":"collect"}]),
            true,
        );
        let response=pending.preview("main","job".into(),request,&settings.library(),&mut |remote|{
            assert!(remote.check_enabled(&disabled).unwrap_err().contains("停用"));
            let request=remote.request(&client).unwrap();
            assert_eq!(request.method().as_str(),"GET");
            assert!(!request.headers().contains_key("cookie"));
            assert!(!request.headers().contains_key("authorization"));
            calls+=1;
            let body=match request.url().as_str(){
                "https://www.douban.com/people/abc-1.2/games?action=wish"=>game("1",NEXT),
                "https://www.douban.com/people/abc-1.2/games?action=wish&start=15"=>game("1",&game("2","")),
                "https://book.douban.com/people/abc-1.2/do"=>r#"<li class="subject-item"><a href="/subject/9/"><img></a><h2><a href="/subject/9/">图书</a></h2><span class="date">2025-03-04</span></li>"#.into(),
                "https://movie.douban.com/people/abc-1.2/collect"=>r#"<div class='item'><li class='title'><a href='https://movie.douban.com/subject/9/'><em>电影</em></a></li></div>"#.into(),
                "https://www.douban.com/feed/people/abc-1.2/interests"=>{
                    let items=(1..=10).map(|n|format!("<item><title><![CDATA[玩过《游戏{n}》]]></title><link>https://www.douban.com/game/{n}/</link><pubDate>Wed, 03 Apr 2024 09:00:00 +0800</pubDate></item>")).collect::<String>();
                    format!("<rss><channel>{items}</channel></rss>")
                }
                _=>panic!()
            };
            Ok(body.into_bytes())
        },&|_|Ok(()),Duration::ZERO).unwrap();
        assert_eq!(calls, 5);
        response
    };
    let p = preview();
    assert_eq!(p["counts"]["added"], 12);
    assert_eq!(p["counts"]["duplicates"], 3);
    assert_eq!(p["rows"][0]["markedOn"], "2025-01-02");
    assert_eq!(p["rows"][0]["after"], "wanted");
    assert_eq!(p["rows"][2]["after"], "active");
    assert_eq!(p["rows"][3]["after"], "completed");
    assert_eq!(p["rows"][4]["markedOn"], "2024-04-03");
    assert_eq!(apply(&pending, &settings, &p, false).unwrap()["added"], 12);
    let before = settings.library().export_sync().unwrap();
    let again = preview();
    assert_eq!(again["counts"]["unchanged"], 12);
    assert_eq!(
        apply(&pending, &settings, &again, false).unwrap()["added"],
        0
    );
    assert_eq!(settings.library().export_sync().unwrap(), before);
}

#[test]
fn douban_restrictions_invalid_scopes_and_pagination_never_send_a_third_request() {
    let root = tempfile::tempdir().unwrap();
    let settings = SettingsFile::sync_fixture(root.path());
    let pending = ExternalImportPending::default();
    let request = || douban(json!([{"category":"game","action":"wish"}]), true);
    let blocked = pending
        .preview(
            "main",
            "blocked".into(),
            request(),
            &settings.library(),
            &mut |_| Err(RESTRICTED.into()),
            &|_| Ok(()),
            Duration::ZERO,
        )
        .unwrap();
    assert_eq!(blocked["partial"], true);
    assert_eq!(blocked["counts"]["added"], 0);
    assert!(
        blocked["warnings"][0]
            .as_str()
            .unwrap()
            .contains("本地 CSV")
    );
    if let Some((_, Stage::Ready(p))) = pending.0.lock().unwrap().as_mut() {
        p.expires = Instant::now();
    }
    assert_eq!(
        apply(&pending, &settings, &blocked, true).unwrap_err(),
        EXPIRED
    );
    for wall in [
        "403",
        "<form id=\"login-form\">",
        "请输入验证码",
        "<title>豆瓣安全验证</title>",
        "foreign",
    ] {
        let mut calls = 0;
        let p = pending
            .preview(
                "main",
                "job".into(),
                request(),
                &settings.library(),
                &mut |_| {
                    calls += 1;
                    match calls {
                        1 if wall == "foreign" => Ok(game(
                            "1",
                            r#"<a rel="next" href="https://example.invalid/?start=15">后页</a>"#,
                        )
                        .into_bytes()),
                        1 => Ok(game("1", NEXT).into_bytes()),
                        2 if wall == "403" => Err(RESTRICTED.into()),
                        2 => Ok(wall.as_bytes().to_vec()),
                        _ => panic!(),
                    }
                },
                &|_| Ok(()),
                Duration::ZERO,
            )
            .unwrap();
        assert_eq!(calls, if wall == "foreign" { 1 } else { 2 });
        assert_eq!(p["partial"], true);
        assert_eq!(p["rows"].as_array().unwrap().len(), 1);
        if wall != "foreign" {
            assert!(
                p["warnings"][0]
                    .as_str()
                    .unwrap()
                    .contains("已保留前面拉取的 1 条记录")
            );
        }
        assert!(apply(&pending, &settings, &p, false).is_err());
        let invalid = vec![Selection {
            row_id: "0".into(),
            decision: ImportDecision::Advance,
        }];
        assert!(
            pending
                .confirm(
                    "main",
                    p["token"].as_str().unwrap(),
                    true,
                    invalid,
                    &settings.library(),
                    &settings,
                    &|_| Ok(())
                )
                .is_err()
        );
        assert_eq!(
            apply(&pending, &settings, &p, true).unwrap()["partial"],
            true
        );
    }
    for id in [
        ".",
        "..",
        "https://douban.com",
        "a/b",
        "a%2Fb",
        "带中文",
        "abc#x",
        "",
    ] {
        let mut req = request();
        if let Request::Douban { user_id, .. } = &mut req {
            *user_id = id.into();
        }
        assert!(
            pending
                .preview(
                    "main",
                    "job".into(),
                    req,
                    &settings.library(),
                    &mut |_| panic!(),
                    &|_| Ok(()),
                    Duration::ZERO
                )
                .is_err()
        );
    }
}
