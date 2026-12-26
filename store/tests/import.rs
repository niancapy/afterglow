use afterglow_store::{
    EventTime::{self, Date, Instant, Unknown},
    add_note, game,
    import::*,
    json::{
        Library,
        sync::{ApplyOutcome, Bundle},
    },
    lifecycle::{self, Action},
    source::SourceWork,
};
use serde_json::{Value, json};
use std::{collections::BTreeMap, fs};

fn manual<'a>(key: &'a str, title: &'a str) -> ImportRecord<'a> {
    ImportRecord {
        category: "book",
        title,
        creation_request_id: Some(key),
        source: None,
        manual_details: None,
        created_at_ms: 1_700_000_000_000,
        archived: false,
        rounds: vec![],
        csv_fields: None,
    }
}

fn period<'a>(start: EventTime<'a>, finish: Option<EventTime<'a>>) -> ImportRoundSpec<'a> {
    ImportRoundSpec {
        start,
        finish,
        progress_percent: None,
        progress_at_ms: None,
    }
}

fn we_read(percent: u8, time: i64) -> ImportRecord<'static> {
    ImportRecord {
        source: Some(SourceWork {
            source_id: "weread",
            source_name: "微信读书",
            category: "book",
            external_id: "001",
            title: "书",
            snapshot: r#"{"has_cover":false}"#,
        }),
        creation_request_id: None,
        rounds: vec![ImportRoundSpec {
            start: Instant(10),
            finish: None,
            progress_percent: Some(percent),
            progress_at_ms: (percent > 0).then_some(time),
        }],
        ..manual("unused", "书")
    }
}

fn merge(local: &Bundle, records: &[ImportRecord], at: i64) -> Bundle {
    build_merged_bundle(local, &plan_batch_import(local, records), &BTreeMap::new(), at).unwrap()
}

fn single(bundle: &Bundle) -> &Value {
    assert_eq!(bundle.work_count(), 1);
    bundle.works().values().next().unwrap()
}

#[test]
fn csv_projection_history_and_exact_reimport_are_lossless_locally() {
    let mut record = manual("eryou:v1:fixture", "=原名");
    record.manual_details = Some(json!({"eryou":{
        "originalType":"书籍", "originalStatus":"放弃", "createdOn":"2023-11-15",
        "facts":{"subtitle":"副标题","credits":"甲、乙","production":"丙","translators":"丁",
            "releaseRaw":"未知年","summary":"第一行\n第二行","pages":321,"minutes":12,"episodes":3},
        "personal":{"ratingRaw":"0.00","tagsRaw":"标签","channel":"渠道","reportedNoteCount":4},
        "origin":{"recordId":"1234567890abcdef12345678","sourceHint":"douban"}
    }}));
    let same = Date("2020-02-29");
    record.rounds = vec![
        period(Unknown, Some(same)),
        period(same, Some(same)),
        period(same, None),
    ];
    record.archived = true;
    let local = merge(&Bundle::default(), &[record], 200);
    let doc = single(&local);
    assert_eq!(doc["format_version"], 1);
    assert_eq!(doc["events"].as_array().unwrap().len(), 6);
    assert_eq!(doc["events"][5]["kind"], "archive");
    assert_eq!(doc["events"][5]["round_id"], 3);
    assert_eq!(doc["events"][5]["occurred_at_ms"], 200);
    assert_eq!(doc["work"]["archived_at_ms"], 200);
    let details = project_eryou("book", &doc["work"]["manual_details_json"]).unwrap();
    assert_eq!(details.version_hint.as_deref(), Some("甲、乙 · 丙"));
    assert_eq!(details.summary.as_deref(), Some("第一行\n第二行"));
    assert_eq!(details.facts.len(), 8);
    assert!(project_eryou("book", &json!({"custom":1})).is_none());
    assert!(
        project_eryou("book", &json!({"eryou":{"facts":{"credits":[],"pages":-1}}}))
            .unwrap()
            .facts
            .is_empty()
    );
    let rows = extract_csv_export_rows(&local);
    assert_eq!(
        rows[0].fields,
        [
            "=原名",
            "副标题",
            "甲、乙",
            "丙",
            "丁",
            "未知年",
            "书籍",
            "放弃",
            "0.00",
            "2020-02-29",
            "",
            "3",
            "2020-02-29~至今; 2020-02-29~2020-02-29; ~2020-02-29",
            "标签",
            "douban",
            "渠道",
            "",
            "第一行\n第二行",
            "321",
            "12",
            "3",
            "4",
            "2023-11-15",
            "1234567890abcdef12345678"
        ]
    );
    let mut cells = rows[0].protected_fields();
    assert_eq!(cells[0], "'=原名");
    for changed in [false, true] {
        if changed {
            cells[1] = "变更".into();
        }
        let input = ImportRecord {
            csv_fields: Some(&cells),
            ..manual("other", &cells[0])
        };
        let plan = plan_batch_import(&local, &[input]);
        let expected = if changed {
            ImportResult::Conflict
        } else {
            ImportResult::Identical
        };
        assert_eq!(plan.rows().unwrap()[0].result, expected);
        assert_eq!(
            build_merged_bundle(&local, &plan, &BTreeMap::new(), 300).unwrap(),
            local
        );
    }
}

#[test]
fn rejects_inconsistent_history_and_invalid_provider_metadata_before_commit() {
    let mut input = manual("test", "书");
    for rounds in [
        vec![period(Date("2021-02-29"), None)],
        vec![period(Instant(100), Some(Instant(99)))],
        vec![period(Instant(5), Some(Instant(10))), period(Instant(9), None)],
        vec![period(Unknown, None), period(Unknown, None)],
    ] {
        input.rounds = rounds;
        assert!(
            plan_batch_import(&Bundle::default(), std::slice::from_ref(&input))
                .rows()
                .is_err()
        );
    }
    for snapshot in [
        r#"{"has_cover":true}"#,
        r#"{"facts":[{"label":"简介","value":1}]}"#,
    ] {
        let mut source = we_read(0, 0);
        source.source.as_mut().unwrap().snapshot = snapshot;
        assert!(plan_batch_import(&Bundle::default(), &[source]).rows().is_err());
    }
    for input in [we_read(101, 20), we_read(100, 9)] {
        assert!(plan_batch_import(&Bundle::default(), &[input]).rows().is_err());
    }
}

#[test]
fn percent_progress_is_monotone_deterministic_and_finishes_once() {
    let mut local = Bundle::default();
    for (percent, time) in [(0, 0), (1, 20), (45, 30), (100, 40)] {
        let next = merge(&local, &[we_read(percent, time)], 100 + time);
        let doc = single(&next);
        let round = &doc["rounds"][0];
        assert_eq!(round["progress_mode"], "fixed");
        assert_eq!(round["target_scaled"], 1000);
        assert_eq!(round["unit_label"], "%");
        let events = doc["events"].as_array().unwrap();
        assert_eq!(
            events.len(),
            match percent {
                0 => 1,
                1 => 2,
                45 => 3,
                _ => 4,
            }
        );
        let last = events.last().unwrap();
        if percent > 0 {
            assert_eq!(last["position_scaled"], i64::from(percent) * 10);
            assert_eq!(last["occurred_at_ms"], time);
            assert_eq!(last["submitted_at_ms"], 100 + time);
        }
        if percent == 100 {
            assert_eq!(last["completion_kind"], "reached");
            assert_eq!(round["outcome"], "completed");
        } else {
            assert_eq!(round["outcome"], "open");
        }
        assert_eq!(merge(&next, &[we_read(percent, time)], 999), next);
        assert_eq!(merge(&local, &[we_read(percent, time)], 100 + time), next);
        if percent == 45 {
            for record in [we_read(1, 50), we_read(46, 29)] {
                let plan = plan_batch_import(&next, &[record]);
                assert_eq!(plan.rows().unwrap()[0].result, ImportResult::Conflict);
                assert_eq!(
                    build_merged_bundle(&next, &plan, &BTreeMap::new(), 500).unwrap(),
                    next
                );
            }
        }
        local = next;
    }
    assert_eq!(merge(&local, &[we_read(45, 60)], 500), local);
    let rows = extract_csv_export_rows(&local);
    assert_eq!(rows[0].fields[14], "wx-read");
    assert_eq!(rows[0].fields[12], "1970-01-01~1970-01-01");
    assert_eq!(rows[0].fields[23], "809ee59b6d79cbde1f1fd086");
    let input = ImportRecord {
        csv_fields: Some(&rows[0].fields),
        ..manual("derived", "书")
    };
    let plan = plan_batch_import(&local, &[input]);
    assert_eq!(plan.rows().unwrap()[0].result, ImportResult::Identical);
    assert_eq!(
        build_merged_bundle(&local, &plan, &BTreeMap::new(), 999).unwrap(),
        local
    );
}

#[test]
fn wanted_and_manual_completion_never_invent_progress() {
    let mut input = we_read(0, 0);
    input.rounds.clear();
    let wanted = merge(&Bundle::default(), &[input], 20);
    assert_eq!(single(&wanted)["rounds"], json!([]));
    assert_eq!(single(&wanted)["events"], json!([]));
    let plan = plan_batch_import(&wanted, &[we_read(45, 30)]);
    assert_eq!(plan.rows().unwrap()[0].result, ImportResult::Conflict);
    assert_eq!(
        build_merged_bundle(&wanted, &plan, &BTreeMap::new(), 40).unwrap(),
        wanted
    );
    let mut input = we_read(100, 0);
    input.rounds[0].progress_at_ms = None;
    input.rounds[0].finish = Some(Unknown);
    let done = merge(&Bundle::default(), &[input], 20);
    assert_eq!(single(&done)["rounds"][0]["progress_mode"], "off");
    assert_eq!(single(&done)["events"][1]["completion_kind"], "manual");
    assert_eq!(single(&done)["events"][1]["time_precision"], "unknown");
}

#[test]
fn duplicate_keys_conflict_as_a_group_and_decisions_are_bound_to_preview() {
    let local = merge(&Bundle::default(), &[manual("a", "同 名")], 1);
    let plan = plan_batch_import(
        &local,
        &[
            manual("b", "同   名"),
            manual("c", "c"),
            manual("c", "c"),
            manual("d", "d"),
            manual("d", "e"),
        ],
    );
    let rows = plan.rows().unwrap();
    assert_eq!(
        rows.iter().map(|row| row.result).collect::<Vec<_>>(),
        [
            ImportResult::Conflict,
            ImportResult::Added,
            ImportResult::Duplicate,
            ImportResult::Conflict,
            ImportResult::Conflict
        ]
    );
    let apply = |id: &str| BTreeMap::from([(id.to_owned(), ImportDecision::Apply)]);
    let next = build_merged_bundle(&local, &plan, &apply("0"), 20).unwrap();
    assert_eq!(next.work_count(), 3);
    assert!(build_merged_bundle(&local, &plan, &apply("4"), 20).is_err());
    assert!(build_merged_bundle(&local, &plan, &apply("other"), 20).is_err());
    assert!(build_merged_bundle(&next, &plan, &BTreeMap::new(), 20).is_err());
}

#[test]
fn apply_is_atomic_and_noop_keeps_the_works_directory() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let lib = Library::new(root.to_owned(), root.join("legacy.sqlite"));
    let (id, local) = lib.export_sync_with_id().unwrap();
    let mut archived = manual("a", "未开始");
    archived.archived = true;
    let mut active = manual("b", "进行中");
    active.rounds = vec![period(Date("2021-12-01"), None)];
    active.archived = true;
    active.manual_details = Some(json!({"eryou":{"originalStatus":"放弃"}}));
    let next = merge(&local, &[archived, active, we_read(45, 80)], 100);
    assert!(lib.apply_import("wrong", &local, &next).is_err());
    let mut broken = next.works().clone();
    broken.values_mut().last().unwrap()["rounds"][0]["target_scaled"] = 1.into();
    assert!(
        lib.apply_import(&id, &local, &Bundle::from_parts(broken, BTreeMap::new()))
            .is_err()
    );
    assert_eq!(lib.export_sync().unwrap(), local);
    assert!(matches!(
        lib.apply_import(&id, &local, &next).unwrap(),
        ApplyOutcome::Complete
    ));
    assert!(lib.apply_import(&id, &local, &local).is_err());
    assert_eq!(lib.export_sync_with_id().unwrap(), (id.clone(), next.clone()));
    assert!(next.works()[r#"["a"]"#]["events"][0]["round_id"].is_null());
    let rows = extract_csv_export_rows(&next);
    assert_eq!(rows[0].fields[7], "归档");
    assert_eq!(rows[1].fields[7], "放弃");
    let inputs: Vec<_> = rows
        .iter()
        .map(|row| ImportRecord {
            csv_fields: Some(&row.fields),
            ..manual("other", &row.fields[0])
        })
        .collect();
    let same = merge(&next, &inputs, 300);
    assert_eq!(same, next);
    let marker = root.join("works").join("keep.txt");
    fs::write(&marker, b"intact").unwrap();
    lib.apply_import(&id, &next, &same).unwrap();
    assert_eq!(fs::read(&marker).unwrap(), b"intact");
    let snap = lib.snapshot().unwrap();
    lib.write(Some((2, snap.revision(2).unwrap())), |db| {
        lifecycle::act(db, 2, Some(1), "restore", Action::Restore)?;
        Ok((2, ()))
    })
    .unwrap();
    assert_eq!(
        extract_csv_export_rows(&lib.export_sync().unwrap())[1].fields[7],
        "正常"
    );
    let snap = lib.snapshot().unwrap();
    lib.write(Some((2, snap.revision(2).unwrap())), |db| {
        lifecycle::act(db, 2, Some(1), "again", Action::Archive)?;
        Ok((2, ()))
    })
    .unwrap();
    assert_eq!(
        extract_csv_export_rows(&lib.export_sync().unwrap())[1].fields[7],
        "归档"
    );
}

#[test]
fn local_notes_pauses_and_restarts_are_protected() {
    let temp = tempfile::tempdir().unwrap();
    let lib = Library::new(temp.path().to_owned(), temp.path().join("legacy"));
    let (id, empty) = lib.export_sync_with_id().unwrap();
    let next = merge(&empty, &[we_read(1, 20)], 30);
    lib.apply_import(&id, &empty, &next).unwrap();
    let snap = lib.snapshot().unwrap();
    lib.write(Some((1, snap.revision(1).unwrap())), |db| {
        add_note(db, 1, "note", "保留")?;
        Ok((1, ()))
    })
    .unwrap();
    let local = lib.export_sync().unwrap();
    let at = single(&local)["events"][2]["occurred_at_ms"].as_i64().unwrap();
    let plan = plan_batch_import(&local, &[we_read(45, at)]);
    assert_eq!(plan.rows().unwrap()[0].result, ImportResult::Conflict);
    assert_eq!(
        build_merged_bundle(&local, &plan, &BTreeMap::new(), at).unwrap(),
        local
    );
    let advance = BTreeMap::from([("0".to_owned(), ImportDecision::Advance)]);
    let advanced = build_merged_bundle(&local, &plan, &advance, at).unwrap();
    assert_eq!(single(&advanced)["events"][2]["note_text"], "保留");
    assert_eq!(single(&advanced)["events"][3]["position_scaled"], 450);
    for (event, action) in [
        ("archive", Action::Archive),
        ("restore", Action::Restore),
        (
            "restart",
            Action::Restart {
                position: "10",
                target: Some("1000"),
            },
        ),
    ] {
        let snap = lib.snapshot().unwrap();
        lib.write(Some((1, snap.revision(1).unwrap())), |db| {
            lifecycle::act(db, 1, Some(1), event, action)?;
            Ok((1, ()))
        })
        .unwrap();
        let old = lib.export_sync().unwrap();
        let plan = plan_batch_import(&old, &[we_read(100, at + 100_000)]);
        assert_eq!(plan.rows().unwrap()[0].result, ImportResult::Conflict);
        assert!(build_merged_bundle(&old, &plan, &advance, at).is_err());
        assert_eq!(
            build_merged_bundle(&old, &plan, &BTreeMap::new(), at).unwrap(),
            old
        );
    }
    let rows = extract_csv_export_rows(&lib.export_sync().unwrap());
    assert_eq!(rows[0].stopped_rounds, 1);
    assert_eq!(rows[0].fields[11], "1");
    assert_eq!(rows[0].fields[21], "1");
}

#[test]
fn metadata_only_preserves_game_format_local_facts_assets_and_legacy_work() {
    let tmp = tempfile::tempdir().unwrap();
    let legacy = tmp.path().join("v1.sqlite");
    let db = rusqlite::Connection::open(&legacy).unwrap();
    db.execute_batch(include_str!("fixtures/v1.sql")).unwrap();
    db.pragma_update(None, "application_id", i32::from_be_bytes(*b"AGLW"))
        .unwrap();
    db.execute_batch("PRAGMA user_version=1; INSERT INTO works VALUES(7,'book','旧书','manual-7',10,NULL);")
        .unwrap();
    drop(db);
    let lib = Library::new(tmp.path().join("collection"), legacy);
    let (id, initial) = lib.export_sync_with_id().unwrap();
    assert_eq!(single(&initial)["format_version"], 1);
    let game_record = |snapshot| ImportRecord {
        source: Some(SourceWork {
            source_id: "douban",
            source_name: "豆瓣",
            category: "game",
            external_id: "001",
            title: "游戏",
            snapshot,
        }),
        creation_request_id: None,
        category: "game",
        rounds: vec![period(Unknown, None)],
        ..manual("unused", "游戏")
    };
    let source =
        game_record(r#"{"summary":"本地简介","facts":[{"label":"作者","value":"原作者"}],"extra":true}"#);
    let next = merge(&initial, &[source], 100);
    lib.apply_import(&id, &initial, &next).unwrap();
    let snap = lib.snapshot().unwrap();
    lib.write(Some((8,snap.revision(8).unwrap())),|db|{
        game::save(db,8,"play",serde_json::from_value(json!({"add_hours":"2.5","platforms":["PC"],
            "round":{"round_id":1,"enabled":true,"unlocked":2,"total":10,"cleared":false,"perfected":false}
        }))?)?;
        add_note(db,8,"note","我的感想")?;
        db.execute("INSERT INTO assets(work_id,asset_key,role,media_type,content) VALUES(8,'cover','cover','image/png',x'0102')",[])?;
        Ok((8,()))
    }).unwrap();
    let old = lib.export_sync().unwrap();
    let snapshot = r#"{"summary":"远端简介","version_hint":"初版","facts":[{"label":"作者","value":"新作者"},{"label":"发行日期","value":"2020"}]}"#;
    let updated = merge(&old, &[game_record(snapshot)], 200);
    let key = r#"["douban","game","001"]"#;
    let doc = &updated.works()[key];
    assert_eq!(doc["format_version"], 2);
    for field in ["game", "events", "rounds", "assets"] {
        assert_eq!(doc[field], old.works()[key][field]);
    }
    assert_eq!(
        doc["work"]["source_snapshot_json"],
        json!({"summary":"本地简介","version_hint":"初版","extra":true,
        "facts":[{"label":"作者","value":"原作者"},{"label":"发行日期","value":"2020"}]})
    );
    assert_eq!(doc["work"]["snapshot_at_ms"], 200);
    assert_eq!(updated.assets(), old.assets());
    assert_eq!(&updated.works()[r#"["manual-7"]"#], single(&initial));
    lib.apply_import(&id, &old, &updated).unwrap();
    assert_eq!(lib.export_sync().unwrap(), updated);
    assert_eq!(merge(&updated, &[game_record(snapshot)], 300), updated);
}

#[test]
fn inserting_an_older_period_does_not_change_later_event_ids() {
    let day = Date("2025-03-01");
    let mut input = manual("x", "书");
    input.rounds = vec![period(day, Some(day)), period(day, None)];
    let first = merge(&Bundle::default(), std::slice::from_ref(&input), 100);
    input
        .rounds
        .insert(0, period(Date("2024-03-01"), Some(Date("2024-03-02"))));
    let second = merge(&Bundle::default(), &[input], 200);
    for index in 0..3 {
        assert_eq!(
            single(&first)["events"][index]["event_id"],
            single(&second)["events"][index + 2]["event_id"]
        );
    }
}

#[test]
fn changed_csv_can_only_fill_missing_facts_by_explicit_choice() {
    let mut record = manual("eryou:v1:a", "书");
    record.manual_details = Some(json!({"custom":"保留","eryou":{
        "origin":{"recordId":"0123456789abcdef12345678"},"facts":{"credits":"原作者"}
    }}));
    let local = merge(&Bundle::default(), std::slice::from_ref(&record), 100);
    let mut fields = extract_csv_export_rows(&local).remove(0).fields;
    fields[17] = "新简介".into();
    record.csv_fields = Some(&fields);
    record.manual_details.as_mut().unwrap()["eryou"]["facts"]["summary"] = "新简介".into();
    let plan = plan_batch_import(&local, &[record]);
    let row = &plan.rows().unwrap()[0];
    assert_eq!(row.result, ImportResult::Conflict);
    assert_eq!(row.default_decision, ImportDecision::Skip);
    let choice = BTreeMap::from([("0".to_string(), ImportDecision::MetadataOnly)]);
    let merged = build_merged_bundle(&local, &plan, &choice, 200).unwrap();
    assert_eq!(single(&merged)["work"]["manual_details_json"]["custom"], "保留");
    assert_eq!(extract_csv_export_rows(&merged)[0].fields, fields);
}

#[test]
fn corrected_progress_and_date_only_start_conflict_without_blocking_other_rows() {
    let original = merge(&Bundle::default(), &[we_read(40, 20)], 30);
    let mut works = original.works().clone();
    works.values_mut().next().unwrap()["events"][1]["position_scaled"] = 300.into();
    let corrected = Bundle::from_parts(works, BTreeMap::new());
    for time in [20, 21] {
        let plan = plan_batch_import(&corrected, &[we_read(40, time), manual("a", "其他")]);
        let rows = plan.rows().unwrap();
        assert_eq!(rows[0].result, ImportResult::Conflict);
        assert_eq!(rows[0].allowed.contains(&ImportDecision::Advance), time == 21);
        assert_eq!(rows[1].result, ImportResult::Added);
    }
    let mut dated = we_read(0, 0);
    dated.rounds[0].start = Date("2025-02-10");
    let local = merge(&Bundle::default(), &[dated], 100);
    let mut progress = we_read(30, 20);
    progress.rounds[0].start = Unknown;
    let plan = plan_batch_import(&local, &[progress, manual("b", "其他")]);
    assert_eq!(plan.rows().unwrap()[0].allowed, [ImportDecision::Skip]);
    assert_eq!(
        build_merged_bundle(&local, &plan, &BTreeMap::new(), 200)
            .unwrap()
            .work_count(),
        2
    );
}
