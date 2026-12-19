use afterglow_store::{EventTime, ManualState, add_note, collect_manual_wanted, json::Library, read_round, record_progress, set_initial_goal, source::{collect_source, refresh_source, SourceWork}, start_round};
use std::{fs, path::PathBuf, time::{SystemTime, UNIX_EPOCH}};

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let path = std::env::temp_dir().join(format!("afterglow-json-{}-{stamp}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn library(&self) -> Library {
        Library::new(self.0.clone(), self.0.join("legacy.sqlite3"))
    }

    fn work(&self, id: i64) -> PathBuf {
        self.0.join("works").join(format!("{id}.json"))
    }
}

impl Drop for Fixture {
    fn drop(&mut self) { fs::remove_dir_all(&self.0).unwrap(); }
}

fn book(library: &Library, request: &str) -> i64 {
    library.write(None, |db| {
        let id = collect_manual_wanted(db, request, "book", "同名")?;
        Ok((id, id))
    }).unwrap()
}

#[test]
fn sync_merges_independent_books_and_rejects_stale_local_commit() {
    use afterglow_store::json::sync::Bundle;
    let first = Fixture::new();
    let other = Fixture::new();
    book(&first.library(), "first");
    book(&other.library(), "other");
    let local = first.library().export_sync().unwrap();
    let remote = other.library().export_sync().unwrap();
    let (both, conflicts) = Bundle::merge(&Bundle::default(), &local, &remote, &Default::default()).unwrap();
    assert!(conflicts.is_empty());
    first.library().apply_sync(&local, &both).unwrap();
    assert_eq!(first.library().export_sync().unwrap(), both);
    assert!(first.library().apply_sync(&local, &remote).is_err());
    assert_eq!(first.library().export_sync().unwrap(), both);
}

#[test]
fn backup_checks_snapshot_fields_and_preserves_legacy_metadata() {
    let source = Fixture::new();
    let library = source.library();
    let work = SourceWork {
        source_id: "fixture", source_name: "测试", category: "book", external_id: "1", title: "历史快照",
        snapshot: r#"{"version_hint":null,"summary":null,"facts":null,"other":1}"#,
    };
    let id = library.write(None, |db| {
        let id = collect_source(db, &work, None, ManualState::Wanted)?;
        Ok((id, id))
    }).unwrap();
    let valid = library.export_sync().unwrap();
    let mut wire = serde_json::to_value(&valid).unwrap();
    let doc = wire["works"].as_object_mut().unwrap().values_mut().next().unwrap();
    doc["work"]["source_snapshot_json"]["version_hint"] = 123.into();
    let damaged = serde_json::to_vec(doc).unwrap();
    let invalid = serde_json::from_value(wire).unwrap();
    let target = Fixture::new();
    let destination = target.library();
    book(&destination, "kept");
    let before = destination.export_sync().unwrap();
    destination.validate_sync(&valid).unwrap();
    assert!(destination.validate_sync(&invalid).unwrap_err().to_string().contains("version_hint"));
    assert!(destination.apply_sync(&before, &invalid).is_err());
    assert_eq!(destination.export_sync().unwrap(), before);

    let good = book(&library, "readable");
    fs::write(source.work(id), &damaged).unwrap();
    let catalog = library.catalog().unwrap();
    assert!(catalog.revision(good).is_some());
    assert!(catalog.revision(id).is_none());
    assert!(catalog.issues.iter().any(|issue| issue.contains("version_hint")));
    assert_eq!(fs::read(source.work(id)).unwrap(), damaged);
}

#[test]
fn backup_limits_repeated_asset_bytes_across_works_before_import() {
    let source = Fixture::new();
    let image = vec![0; 1024 * 1024];
    for external_id in ["1", "2"] {
        let work = SourceWork {
            source_id: "fixture", source_name: "测试", category: "book", external_id,
            title: "共用图片", snapshot: r#"{"has_cover":true}"#,
        };
        source.library().write(None, |db| {
            let id = collect_source(db, &work, Some(("image/png", &image)), ManualState::Wanted)?;
            Ok((id, ()))
        }).unwrap();
    }
    let shared = source.library().export_sync().unwrap();
    let target = Fixture::new();
    let library = target.library();
    book(&library, "kept");
    let before = library.export_sync().unwrap();
    library.validate_sync(&shared).unwrap();
    let mut wire = serde_json::to_value(shared).unwrap();
    for doc in wire["works"].as_object_mut().unwrap().values_mut() {
        let assets = doc["assets"].as_array_mut().unwrap();
        let mut detail = assets[0].clone();
        detail["role"] = "detail".into();
        for index in 0..32 {
            detail["asset_key"] = format!("detail-{index}").into();
            assets.push(detail.clone());
        }
    }
    // 两部作品共 66 次引用，首份之外还需 65 MiB。
    let oversized = serde_json::from_value(wire.clone()).unwrap();
    assert!(library.validate_sync(&oversized).unwrap_err().to_string().contains("64 MiB"));
    assert!(library.apply_sync(&before, &oversized).is_err());
    let first = wire["works"].as_object_mut().unwrap().values_mut().next().unwrap();
    first["assets"].as_array_mut().unwrap().pop();
    let at_limit = serde_json::from_value(wire).unwrap();
    library.validate_sync(&at_limit).unwrap();
    assert_eq!(library.export_sync().unwrap(), before);
    assert_eq!(fs::read_dir(target.0.join("assets")).unwrap().count(), 0);
}

#[test]
fn sync_recovers_interrupted_directory_switch_and_keeps_committed_version() {
    let fixture=Fixture::new();let library=fixture.library();book(&library,"previous");
    let original=library.export_sync().unwrap();let stage=fixture.0.join(".afterglow-sync-recovery");
    fs::create_dir_all(stage.join("previous")).unwrap();
    fs::write(fixture.0.join("sync-journal"),".afterglow-sync-recovery").unwrap();
    fs::rename(fixture.0.join("works"),stage.join("previous/works")).unwrap();
    assert_eq!(fixture.library().export_sync().unwrap(),original);
    fs::write(fixture.0.join("sync-journal"),".afterglow-sync-recovery").unwrap();
    fs::rename(fixture.0.join("works"),stage.join("previous/works")).unwrap();
    fs::create_dir(fixture.0.join("works")).unwrap();
    assert!(fixture.library().export_sync().is_err());
    assert!(fixture.0.join("sync-journal").is_file());
    use sha2::{Digest,Sha256};
    let empty=Sha256::digest(b"{}").iter().map(|byte|format!("{byte:02x}")).collect::<String>();
    let journal=fixture.0.join("sync-journal");
    let record=|expected:&str|serde_json::json!({"stage":".afterglow-sync-recovery","original":"previous","expected":expected}).to_string();
    fs::write(&journal,record("different")).unwrap();
    assert!(fixture.library().export_sync().is_err());
    assert!(journal.is_file());
    fs::create_dir(stage.join("works")).unwrap();
    fs::write(&journal,record(&empty)).unwrap();
    assert!(fixture.library().export_sync().is_err());
    assert!(journal.is_file());
    fs::remove_dir(fixture.0.join("works")).unwrap();
    fs::rename(stage.join("works"),fixture.0.join("works")).unwrap();
    assert_eq!(fixture.library().export_sync().unwrap().work_count(),0);
    assert!(!journal.exists());
    assert!(stage.join("previous/works/1.json").is_file());
}

#[test]
fn two_game_rounds_reexport_in_stable_order_after_first_pull() {
    use afterglow_store::{collect_manual,game,lifecycle::{act,Action},json::sync::Bundle};
    let first=Fixture::new();let other=Fixture::new();
    first.library().write(None,|db| {
        let work=collect_manual(db,"zz-first","game","游戏",ManualState::Wanted)?;
        let mut round=start_round(db,work,None,"z-first")?;
        for request in ["record-one","record-two"] {
            game::save(db,work,request,serde_json::from_value(serde_json::json!({"round":{"round_id":round,"enabled":true,"unlocked":1,"total":3,"cleared":false,"perfected":false}}))?)?;
            if request=="record-one" {act(db,work,Some(round),"finish",Action::Finish{position:"0",target:None})?;round=start_round(db,work,Some(round),"a-second")?;}
        }
        Ok((work,()))
    }).unwrap();
    let exported=first.library().export_sync().unwrap();
    let mut old_wire=serde_json::to_value(&exported).unwrap();
    let work=old_wire["works"].as_object_mut().unwrap().values_mut().next().unwrap();
    work["game"]["rounds"].as_array_mut().unwrap().reverse();
    assert_eq!(serde_json::from_value::<Bundle>(old_wire).unwrap(),exported);
    other.library().apply_sync(&Bundle::default(),&exported).unwrap();
    assert_eq!(other.library().export_sync().unwrap(),exported);
}

#[test]
fn sync_preserves_independent_notes_and_previews_delete_versus_edit() {
    use afterglow_store::json::sync::Bundle;
    let first=Fixture::new();let other=Fixture::new();book(&first.library(),"one");
    let base=first.library().export_sync().unwrap();other.library().apply_sync(&Bundle::default(),&base).unwrap();
    for (fixture,note) in [(&first,"first"),(&other,"other")] {fixture.library().write(None,|db|{add_note(db,1,note,note)?;Ok((1,()))}).unwrap();}
    let local=first.library().export_sync().unwrap();let remote=other.library().export_sync().unwrap();
    let (merged,conflicts)=Bundle::merge(&base,&local,&remote,&Default::default()).unwrap();assert!(conflicts.is_empty());
    first.library().apply_sync(&local,&merged).unwrap();let db=first.library().snapshot().unwrap().db;
    assert_eq!(db.query_row("SELECT count(*) FROM events WHERE kind='note'",[],|row|row.get::<_,i64>(0)).unwrap(),2);
    let (_,conflicts)=Bundle::merge(&base,&Bundle::default(),&remote,&Default::default()).unwrap();assert_eq!(conflicts.len(),1);assert!(conflicts[0].local.is_none());
}

#[test]
fn old_game_upgrades_on_edit_and_invalid_achievement_backup_is_rejected() {
    let source = Fixture::new();
    let library = source.library();
    library.snapshot().unwrap();
    let old = br#"{"format_version":1,"work":{"work_id":1,"category":"game","title":"game","creation_request_id":"legacy","created_at_ms":1},"rounds":[{"round_id":1,"round_order":1,"outcome":"open","progress_mode":"ongoing","unit_label":"level"}],"events":[{"event_id":"s","round_id":1,"event_order":1,"kind":"start","time_precision":"unknown","submitted_at_ms":1}],"assets":[]}"#;
    fs::write(source.work(1), old).unwrap();
    let snapshot = library.work_snapshot(1).unwrap();
    assert_eq!(fs::read(source.work(1)).unwrap(), old);
    library.write(Some((1,snapshot.revision(1).unwrap())), |db| {
        afterglow_store::game::save(db,1,"play",serde_json::from_value(serde_json::json!({
            "add_hours":"50.5", "platforms":["PC","Switch"],
            "round":{"round_id":1,"enabled":true,"total":40,"unlocked":40,"cleared":false,"perfected":false}
        }))?)?;
        Ok((1,()))
    }).unwrap();
    let bytes = fs::read(source.work(1)).unwrap();
    let document: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(document["format_version"], 2);
    let destination = Fixture::new();
    assert_eq!(destination.library().restore_empty(&source.0).unwrap(), 1);
    assert_eq!(fs::read(destination.work(1)).unwrap(), bytes);
    let empty = Fixture::new();
    for (field, invalid) in [("/game/rounds/0/unlocked", 41.into()), ("/game/work/platforms_json/0", "\tPC".into()),
        ("/game/rounds/0/unlocked",28.into()),("/game/events/0/unlocked",28.into()),("/game/rounds",serde_json::json!([])),
        ("/game/events/0/all_achievements",0.into())] {
        let mut broken = document.clone();
        *broken.pointer_mut(field).unwrap() = invalid;
        fs::write(source.work(1), serde_json::to_vec(&broken).unwrap()).unwrap();
        assert!(empty.library().restore_empty(&source.0).is_err(), "{field}");
        assert!(!empty.work(1).exists());
    }
    let mut broken = document.clone();
    broken["game"]["rounds"][0]["unlocked"] = 28.into();
    broken["game"]["events"][0]["unlocked"] = 28.into();
    fs::write(source.work(1),serde_json::to_vec(&broken).unwrap()).unwrap();
    assert!(empty.library().restore_empty(&source.0).is_err());
    assert!(!empty.work(1).exists());
    assert_eq!(fs::read(destination.work(1)).unwrap(), bytes);
}

#[test]
fn same_external_id_from_two_sources_survives_reopen_and_restore() {
    let original = Fixture::new();
    let samples = [
        ("bangumi", "Bangumi", r#"{"version_hint":"初版"}"#, b"first".as_slice(), "3", 30),
        ("douban", "豆瓣", r#"{"version_hint":"再版"}"#, b"second".as_slice(), "7", 70),
    ];
    let mut ids = Vec::new();
    for (source_id, source_name, snapshot, cover, position, _) in samples {
        let work = SourceWork {source_id, source_name, category:"book", external_id:"001", title:"同名", snapshot};
        let library = original.library();
        let id = library.write(None, |db| {
            let id = collect_source(db, &work, Some(("image/png", cover)), ManualState::Active {start:EventTime::Unknown})?;
            Ok((id, id))
        }).unwrap();
        assert!(!ids.contains(&id), "不同来源应产生独立收藏");
        ids.push(id);
        library.write(None, |db| {
            assert_eq!(collect_source(db, &work, None, ManualState::Wanted)?, id);
            let round = db.query_row("SELECT round_id FROM rounds WHERE work_id=?1", [id], |row| row.get(0))?;
            set_initial_goal(db, round, "章", Some("9"))?;
            record_progress(db, round, &format!("{source_id}-progress"), position)?;
            Ok((id, ()))
        }).unwrap();
    }
    let restored = Fixture::new();
    assert_eq!(restored.library().restore_empty(&original.0).unwrap(), 2);
    for fixture in [&original, &restored] {
        let reopened = fixture.library().snapshot().unwrap();
        assert!(reopened.issues.is_empty());
        for (&id, (source_id, source_name, snapshot, cover, _, scaled)) in ids.iter().zip(samples) {
            let (stored_id, name, document, bytes, round, event): (String, String, String, Vec<u8>, i64, String) = reopened.db.query_row(
                "SELECT source_id,source_name,source_snapshot_json,content,round_id,event_id FROM works JOIN assets USING(work_id)
                 JOIN events USING(work_id) WHERE work_id=?1 AND external_id='001' AND asset_key='cover' AND kind='start'", [id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?, row.get(5)?))).unwrap();
            assert_eq!((stored_id.as_str(), name.as_str(), document.as_str(), bytes.as_slice()), (source_id, source_name, snapshot, cover));
            assert!(event.starts_with(&format!("{source_id}-start:")));
            assert_eq!(read_round(&reopened.db, round).unwrap().position_scaled, scaled);
        }
    }
}

#[test]
fn imdb_screen_identity_and_personal_records_survive_reopen_and_restore() {
    let original = Fixture::new();
    let samples = [("bangumi", "Bangumi", "3864"), ("douban", "豆瓣", "1393859"), ("imdb", "IMDb", "tt0108778")];
    let snapshot = r#"{"version_hint":"剧集 · 1994-2004","facts":[{"label":"类型","value":"剧集"},{"label":"年份","value":"1994-2004"},{"label":"IMDb ID","value":"tt0108778"}],"has_cover":true}"#;
    let cover = b"GIF89a\x01\0\x01\0\x80\0\0\0\0\0\xff\xff\xff,\0\0\0\0\x01\0\x01\0\0\x02\x02D\x01\0;";
    let ids = samples.map(|(source_id, source_name, external_id)| {
        let is_imdb = source_id == "imdb";
        let work = SourceWork { source_id, source_name, category: "screen", external_id, title: "老友记",
            snapshot: if is_imdb { snapshot } else { "{}" } };
        original.library().write(None, |db| {
            let id = collect_source(db, &work, is_imdb.then_some(("image/gif", cover.as_slice())), ManualState::Wanted)?;
            Ok((id, id))
        }).unwrap()
    });
    let imdb_id = ids[2];
    let round = original.library().write(None, |db| {
        let round = start_round(db, imdb_id, None, "imdb-start")?;
        set_initial_goal(db, round, "集", Some("24"))?;
        record_progress(db, round, "imdb-watched", "3")?;
        add_note(db, imdb_id, "imdb-note", "下次从第四集继续")?;
        Ok((imdb_id, round))
    }).unwrap();
    let check = |fixture: &Fixture| {
        let reopened = fixture.library().snapshot().unwrap();
        assert!(reopened.issues.is_empty());
        for ((source_id, source_name, external_id), id) in samples.into_iter().zip(ids) {
            let found: i64 = reopened.db.query_row(
                "SELECT work_id FROM works WHERE source_id=?1 AND source_name=?2 AND category='screen' AND external_id=?3 AND title='老友记'",
                [source_id, source_name, external_id], |row| row.get(0)).unwrap();
            assert_eq!(found, id);
        }
        let (document, bytes): (String, Vec<u8>) = reopened.db.query_row(
            "SELECT source_snapshot_json,content FROM works JOIN assets USING(work_id) WHERE work_id=?1 AND asset_key='cover' AND media_type='image/gif'",
            [imdb_id], |row| Ok((row.get(0)?, row.get(1)?))).unwrap();
        assert_eq!(serde_json::from_str::<serde_json::Value>(&document).unwrap(), serde_json::from_str::<serde_json::Value>(snapshot).unwrap());
        assert_eq!(bytes.as_slice(), cover);
        let progress = read_round(&reopened.db, round).unwrap();
        assert_eq!((progress.unit.as_deref(), progress.position_scaled, progress.target_scaled), (Some("集"), 30, Some(240)));
        let note: String = reopened.db.query_row(
            "SELECT note_text FROM events WHERE work_id=?1 AND round_id=?2 AND event_id='imdb-note' AND kind='note'",
            [imdb_id, round], |row| row.get(0)).unwrap();
        assert_eq!(note, "下次从第四集继续");
    };
    check(&original);
    let restored = Fixture::new();
    assert_eq!(restored.library().restore_empty(&original.0).unwrap(), 3);
    drop(original);
    check(&restored);
}

#[test]
fn weread_verified_refresh_preserves_personal_rounds_notes_and_cover() {
    for (position, outcome) in [(8, "open"), (10, "completed")] {
        let original = Fixture::new();
        let library = original.library();
        let work = SourceWork {
            source_id: "weread", source_name: "微信读书", category: "book", external_id: "49965071",
            title: "全民转职：九星圣辅！毒奶走天下", snapshot: r#"{"facts":[{"label":"当前目录","value":"56"}],"has_cover":true}"#,
        };
        let id = library.write(None, |db| {
            let id = collect_source(db, &work, Some(("image/jpeg", b"cover")), ManualState::Wanted)?;
            Ok((id, id))
        }).unwrap();
        let round = library.write(None, |db| {
            let round = start_round(db, id, None, "started")?;
            set_initial_goal(db, round, "章", Some("10"))?;
            record_progress(db, round, "read", &position.to_string())?;
            add_note(db, id, "note", "读到这里")?;
            Ok((id, round))
        }).unwrap();
        let update = SourceWork { snapshot: r#"{"facts":[{"label":"当前目录","value":"57"}],"has_cover":false}"#, ..work };
        library.write(None, |db| {
            refresh_source(db, id, &update, None)?;
            Ok((id, ()))
        }).unwrap();
        let saved = original.library().work_snapshot(id).unwrap();
        let snapshot: String = saved.db.query_row("SELECT source_snapshot_json FROM works WHERE work_id=?1", [id], |row| row.get(0)).unwrap();
        let snapshot: serde_json::Value = serde_json::from_str(&snapshot).unwrap();
        assert_eq!(snapshot["facts"][0]["value"], "57");
        assert_eq!(snapshot["has_cover"], true);
        let cover: Vec<u8> = saved.db.query_row("SELECT content FROM assets WHERE work_id=?1 AND asset_key='cover'", [id], |row| row.get(0)).unwrap();
        assert_eq!(cover, b"cover");
        let progress = read_round(&saved.db, round).unwrap();
        assert_eq!((progress.outcome.as_str(), progress.position_scaled, progress.target_scaled), (outcome, position * 10, Some(100)));
        let (events, notes): (i64, i64) = saved.db.query_row("SELECT count(*),sum(note_text IS '读到这里') FROM events WHERE work_id=?1", [id], |row| Ok((row.get(0)?, row.get(1)?))).unwrap();
        assert_eq!((events, notes), (3, 1));
    }
}

#[test]
fn weread_original_reopens_offline_and_restores_with_cover_and_progress() {
    let original = Fixture::new();
    let work = SourceWork {
        source_id: "weread", source_name: "微信读书", category: "book", external_id: "23432302",
        title: "九星毒奶", snapshot: r#"{"facts":[{"label":"作者","value":"育"}]}"#,
    };
    let cover = b"GIF89a\x01\0\x01\0\x80\0\0\0\0\0\xff\xff\xff,\0\0\0\0\x01\0\x01\0\0\x02\x02D\x01\0;";
    let id = original.library().write(None, |db| {
        let id = collect_source(db, &work, Some(("image/gif", cover)), ManualState::Wanted)?;
        Ok((id, id))
    }).unwrap();
    let round = original.library().write(None, |db| {
        let round = start_round(db, id, None, "weread-start")?;
        set_initial_goal(db, round, "章", Some("10"))?;
        record_progress(db, round, "weread-first", "3")?;
        Ok((id, round))
    }).unwrap();
    let check = |fixture: &Fixture, position| {
        let saved = fixture.library().work_snapshot(id).unwrap();
        let found: (String, String, String, String, String, String, Vec<u8>) = saved.db.query_row(
            "SELECT source_id,source_name,category,external_id,title,source_snapshot_json,content FROM works JOIN assets USING(work_id) WHERE work_id=?1 AND asset_key='cover'", [id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?, row.get(5)?, row.get(6)?))).unwrap();
        assert_eq!((found.0.as_str(), found.1.as_str(), found.2.as_str(), found.3.as_str(), found.4.as_str(), found.5.as_str()),
            (work.source_id, work.source_name, work.category, work.external_id, work.title, work.snapshot));
        assert_eq!(found.6.as_slice(), cover);
        let progress = read_round(&saved.db, round).unwrap();
        assert_eq!((progress.position_scaled, progress.target_scaled), (position, Some(100)));
    };
    check(&original, 30);
    original.library().write(None, |db| Ok((id, record_progress(db, round, "weread-offline", "7")?))).unwrap();
    let restored = Fixture::new();
    assert_eq!(restored.library().restore_empty(&original.0).unwrap(), 1);
    check(&restored, 70);
}

#[test]
fn qidian_verified_refresh_and_offline_restore_preserve_local_records() {
    let original = Fixture::new();
    let library = original.library();
    let work = SourceWork {
        source_id: "qidian", source_name: "起点中文网", category: "book", external_id: "1035420986",
        title: "玄鉴仙族", snapshot: r#"{"facts":[{"label":"当前目录","value":"1727"}],"has_cover":true}"#,
    };
    let cover = b"GIF89a\x01\0\x01\0\x80\0\0\0\0\0\xff\xff\xff,\0\0\0\0\x01\0\x01\0\0\x02\x02D\x01\0;";
    let (id, round) = library.write(None, |db| {
        let id = collect_source(db, &work, Some(("image/gif", cover)), ManualState::Wanted)?;
        let round = start_round(db, id, None, "qidian-start")?;
        set_initial_goal(db, round, "章", Some("100"))?;
        record_progress(db, round, "qidian-read", "9")?;
        add_note(db, id, "qidian-note", "追更记录")?;
        Ok((id, (id, round)))
    }).unwrap();
    let update = SourceWork { snapshot: r#"{"facts":[{"label":"当前目录","value":"1728"}],"has_cover":false}"#, ..work };
    library.write(None, |db| {
        refresh_source(db, id, &update, None)?;
        Ok((id, ()))
    }).unwrap();
    let restored = Fixture::new();
    assert_eq!(restored.library().restore_empty(&original.0).unwrap(), 1);
    let saved = restored.library().work_snapshot(id).unwrap();
    let found: (String, String, String, String, Vec<u8>) = saved.db.query_row(
        "SELECT source_id,source_name,external_id,source_snapshot_json,content FROM works JOIN assets USING(work_id) WHERE work_id=?1 AND asset_key='cover'",
        [id], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?))).unwrap();
    let snapshot: serde_json::Value = serde_json::from_str(&found.3).unwrap();
    assert_eq!((found.0.as_str(), found.1.as_str(), found.2.as_str(), found.4.as_slice()), ("qidian", "起点中文网", "1035420986", cover.as_slice()));
    assert_eq!((snapshot["facts"][0]["value"].as_str(), snapshot["has_cover"].as_bool()), (Some("1728"), Some(true)));
    let progress = read_round(&saved.db, round).unwrap();
    assert_eq!((progress.position_scaled, progress.target_scaled), (90, Some(1000)));
    assert_eq!(saved.db.query_row("SELECT note_text FROM events WHERE work_id=?1 AND kind='note'", [id], |row| row.get::<_, String>(0)).unwrap(), "追更记录");
}

#[test]
fn a_read_never_rewrites_an_edited_work_and_a_stale_save_preserves_it() {
    let fixture = Fixture::new();
    let first_instance = fixture.library();
    let first = book(&first_instance, "first");
    let second = book(&first_instance, "second");
    assert_ne!(first, second);
    let old = first_instance.work_snapshot(first).unwrap();
    let revision = old.revision(first).unwrap();
    let edited = [fs::read(fixture.work(first)).unwrap(), b"\n".to_vec()].concat();
    fs::write(fixture.work(first), &edited).unwrap();
    assert!(fixture.library().snapshot().unwrap().issues.is_empty());
    assert_eq!(fs::read(fixture.work(first)).unwrap(), edited);
    let save = first_instance.write(Some((first,revision)), |db| Ok((first,add_note(db,first,"note","草稿")?)));
    assert!(save.unwrap_err().to_string().contains("重新载入"));
    assert_eq!(fs::read(fixture.work(first)).unwrap(), edited);
    assert!(!fixture.0.join("legacy.sqlite3").exists());
}

#[test]
fn damaged_work_and_future_format_preserve_disk_and_allow_reading_valid_records() {
    let fixture = Fixture::new();
    let library = fixture.library();
    let good = book(&library, "good");
    let damaged = book(&library, "damaged");
    let path = fixture.work(damaged);
    let good_bytes = fs::read(fixture.work(good)).unwrap();
    fs::write(&path, b"{").unwrap();
    let loaded = library.snapshot().unwrap();
    assert!(loaded.revision(good).is_some());
    assert!(loaded.issues.iter().any(|issue| issue.contains(&format!("{damaged}.json"))));
    let manifest = fixture.0.join("library.json");
    let mut header: serde_json::Value = serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
    header["version"] = 17.into();
    fs::write(&manifest, serde_json::to_vec(&header).unwrap()).unwrap();
    let save = library.write(None, |db| Ok((collect_manual_wanted(db,"third","book","新书")?,())));
    assert!(save.unwrap_err().to_string().contains("library.json"));
    assert_eq!(fs::read(&path).unwrap(), b"{");
    assert_eq!(fs::read(fixture.work(good)).unwrap(), good_bytes);
}

#[test]
fn carry_only_collection_to_an_offline_folder_and_finish_exactly_once() {
    let original = Fixture::new();
    let library = original.library();
    let id = book(&library,"nine");
    let round = library.write(None, |db| {
        let round = start_round(db,id,None,"start-nine")?;
        set_initial_goal(db,round,"章",Some("9"))?;
        record_progress(db,round,"three","3")?;
        Ok((id,round))
    }).unwrap();
    let offline = Fixture::new();
    for directory in ["works","assets"] { fs::create_dir(offline.0.join(directory)).unwrap(); }
    fs::copy(original.0.join("library.json"),offline.0.join("library.json")).unwrap();
    fs::copy(original.work(id),offline.work(id)).unwrap();
    let settings = offline.0.join("settings.json");
    fs::write(&settings,b"{\"timeZone\":\"UTC\"}").unwrap();
    let library = offline.library();
    let before = fs::read(offline.work(id)).unwrap();
    let failed: afterglow_store::Result<()> = library.write(None, |db| {
        record_progress(db,round,"finish","9")?;
        Err("模拟保存中断".into())
    });
    assert!(failed.is_err());
    assert_eq!(fs::read(offline.work(id)).unwrap(),before);
    for _ in 0..2 {
        library.write(None, |db| Ok((id,record_progress(db,round,"finish","9")?))).unwrap();
    }
    let reopened = offline.library().snapshot().unwrap();
    let count: i64 = reopened.db.query_row("SELECT count(*) FROM events WHERE completion_kind IS NOT NULL",[],|row| row.get(0)).unwrap();
    assert_eq!(count,1);
    assert_eq!(afterglow_store::read_round(&reopened.db,round).unwrap().outcome,"completed");
    assert_eq!(fs::read(&settings).unwrap(),b"{\"timeZone\":\"UTC\"}");
    assert!(!offline.0.join("legacy.sqlite3").exists());
}

#[test]
fn restore_validates_in_isolation_before_switching_an_empty_shelf() {
    let source = Fixture::new();
    let id = book(&source.library(), "restored");
    let work_path = source.work(id);
    let valid = fs::read(&work_path).unwrap();
    let target = Fixture::new();
    let library = target.library();
    let settings = target.0.join("settings.json");
    fs::write(&settings, b"{\"layout\":\"detail\"}").unwrap();
    fs::write(&work_path, b"{").unwrap();
    assert!(library.restore_empty(&source.0).is_err());
    assert!(!target.work(id).exists());
    fs::write(&work_path, &valid).unwrap();
    assert_eq!(library.restore_empty(&source.0).unwrap(), 1);
    let before = fs::read(target.work(id)).unwrap();
    assert!(library.restore_empty(&source.0).is_err());
    assert_eq!(fs::read(target.work(id)).unwrap(), before);
    assert_eq!(fs::read(&settings).unwrap(), b"{\"layout\":\"detail\"}");
    assert!(library.work_snapshot(id).unwrap().revision(id).is_some());
}

#[test]
fn final_check_detects_an_edit_during_the_save() {
    let fixture = Fixture::new();
    let library = fixture.library();
    let id = book(&library, "during-save");
    let path = fixture.work(id);
    let edited = [fs::read(&path).unwrap(), b"  \n".to_vec()].concat();
    let result = library.write(None, |db| {
        add_note(db,id,"note","正在保存")?;
        fs::write(&path, &edited)?;
        Ok((id, ()))
    });
    assert!(result.unwrap_err().to_string().contains("重新载入"));
    assert_eq!(fs::read(&path).unwrap(), edited);
}

#[test]
fn deleting_a_work_keeps_a_cover_newly_referenced_by_another_file() {
    let fixture = Fixture::new();
    let library = fixture.library();
    let first = library.write(None, |db| {
        let id = collect_manual_wanted(db,"with-cover","book","第一本")?;
        db.execute("INSERT INTO assets(work_id,asset_key,role,media_type,content) VALUES(?1,'cover','cover','image/png',x'0123')",[id])?;
        Ok((id,id))
    }).unwrap();
    let second = book(&library,"second");
    let first_document: serde_json::Value = serde_json::from_slice(&fs::read(fixture.work(first)).unwrap()).unwrap();
    let second_path = fixture.work(second);
    let mut second_document: serde_json::Value = serde_json::from_slice(&fs::read(&second_path).unwrap()).unwrap();
    second_document["assets"] = first_document["assets"].clone();
    let delete = |db: &rusqlite::Connection, id| -> afterglow_store::Result<()> {
        db.execute("DELETE FROM assets WHERE work_id=?1",[id])?;
        db.execute("DELETE FROM works WHERE work_id=?1",[id])?;
        Ok(())
    };
    library.write(None, |db| {
        fs::write(&second_path, serde_json::to_vec(&second_document)?)?;
        Ok((first,delete(db,first)?))
    }).unwrap();
    assert!(library.work_snapshot(second).is_ok());
    library.write(None, |db| Ok((second,delete(db,second)?))).unwrap();
    assert_eq!(fs::read_dir(fixture.0.join("assets")).unwrap().count(),0);
}
