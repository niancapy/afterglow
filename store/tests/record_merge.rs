use afterglow_store::{
    EventTime, ManualState, add_note, collect_manual,
    json::{
        Library,
        sync::{Bundle, Side},
    },
    record_progress, set_initial_goal,
};
use std::{collections::BTreeMap, fs, path::Path};

fn device(root: &Path) -> Library {
    Library::new(root.to_owned(), root.join("old.sqlite3"))
}

fn original(library: &Library) -> Bundle {
    library
        .write(None, |db| {
            let work = collect_manual(
                db,
                "three-body",
                "book",
                "三体",
                ManualState::Active {
                    start: EventTime::Date("2024-05-01"),
                },
            )?;
            set_initial_goal(db, 1, "章", Some("9"))?;
            Ok((work, ()))
        })
        .unwrap();
    library.export_sync().unwrap()
}

#[test]
fn progress_and_note_on_separate_devices_merge_without_choice() {
    let left_root = tempfile::tempdir().unwrap();
    let right_root = tempfile::tempdir().unwrap();
    let left = device(left_root.path());
    let right = device(right_root.path());
    let base = original(&left);
    right.apply_sync(&Bundle::default(), &base).unwrap();
    left.write(None, |db| {
        record_progress(db, 1, "progress", "3")?;
        Ok((1, ()))
    })
    .unwrap();
    right
        .write(None, |db| {
            add_note(db, 1, "thought", "另一端的感想")?;
            Ok((1, ()))
        })
        .unwrap();
    let local = left.export_sync().unwrap();
    let (next, conflicts) = Bundle::merge(
        &base,
        &local,
        &right.export_sync().unwrap(),
        &BTreeMap::new(),
    )
    .unwrap();
    assert!(conflicts.is_empty());
    left.apply_sync(&local, &next).unwrap();
    let db = left.snapshot().unwrap().db;
    assert_eq!(
        db.query_row(
            "SELECT count(*) FROM events WHERE event_id IN ('thought','progress')",
            [],
            |row| row.get::<_, i64>(0)
        )
        .unwrap(),
        2
    );
}

#[test]
fn folder_preview_selects_one_start_date_and_keeps_both_dated_notes_on_repeat() {
    for (side, expected_date) in [(Side::Local, "2024-05-02"), (Side::Remote, "2024-05-03")] {
        let left_root = tempfile::tempdir().unwrap();
        let right_root = tempfile::tempdir().unwrap();
        let left = device(left_root.path());
        let right = device(right_root.path());
        let base = original(&left);
        right.apply_sync(&Bundle::default(), &base).unwrap();
        for (library, date, note) in [
            (&left, "2024-05-02", "left-note"),
            (&right, "2024-05-03", "right-note"),
        ] {
            library
                .write(None, |db| {
                    db.execute(
                        "UPDATE events SET occurred_on=?1 WHERE kind='start'",
                        [date],
                    )?;
                    add_note(db, 1, note, "同一天的两份感想")?;
                    db.execute(
                        "UPDATE events SET occurred_at_ms=1714780800000 WHERE kind='note'",
                        [],
                    )?;
                    Ok((1, ()))
                })
                .unwrap();
        }
        fs::remove_file(right_root.path().join("library.lock")).unwrap();
        for pass in 0..2 {
            let preview = left.preview_backup(right_root.path()).unwrap();
            assert_eq!(
                (preview.matched_works, preview.added_events),
                (1, usize::from(pass == 0))
            );
            if pass == 0 || expected_date == "2024-05-02" {
                assert_eq!(preview.conflicts.len(), 1);
                assert!(preview.conflicts[0].local_value.contains("2024-05-02"));
                assert!(preview.conflicts[0].remote_value.contains("2024-05-03"));
            }
            let choices = preview
                .conflicts
                .iter()
                .map(|item| (item.key.clone(), side.clone()))
                .collect();
            left.apply_backup(right_root.path(), &preview.token, &choices)
                .unwrap();
            let snapshot = left.snapshot().unwrap();
            assert_eq!(
                snapshot
                    .db
                    .query_row(
                        "SELECT count(*), min(occurred_on) FROM events WHERE kind='start'",
                        [],
                        |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
                    )
                    .unwrap(),
                (1, expected_date.to_owned())
            );
            assert_eq!(
                snapshot
                    .db
                    .query_row(
                        "SELECT count(*) FROM events WHERE kind='note' AND occurred_at_ms=1714780800000",
                        [],
                        |row| row.get::<_, i64>(0)
                    )
                    .unwrap(),
                2
            );
        }
        assert!(!right_root.path().join("library.lock").exists());
    }
}

#[test]
fn backup_source_is_read_only_and_either_changed_library_expires_preview() {
    let left_root = tempfile::tempdir().unwrap();
    let right_root = tempfile::tempdir().unwrap();
    let left = device(left_root.path());
    let right = device(right_root.path());
    let first = original(&left);
    assert!(left.preview_backup(right_root.path()).is_err());
    assert_eq!(fs::read_dir(right_root.path()).unwrap().count(), 0);
    right.apply_sync(&Bundle::default(), &first).unwrap();
    for changed in [&left, &right] {
        let preview = left.preview_backup(right_root.path()).unwrap();
        changed
            .write(None, |db| {
                add_note(db, 1, "changed", "预览后写入")?;
                Ok((1, ()))
            })
            .unwrap();
        let expected = left.export_sync().unwrap();
        assert!(
            left.apply_backup(right_root.path(), &preview.token, &BTreeMap::new())
                .is_err()
        );
        assert_eq!(left.export_sync().unwrap(), expected);
    }
}

#[test]
fn incompatible_completion_choices_keep_compatible_progress_and_both_notes() {
    for side in [Side::Local, Side::Remote] {
        let left_root = tempfile::tempdir().unwrap();
        let right_root = tempfile::tempdir().unwrap();
        let left = device(left_root.path());
        let right = device(right_root.path());
        let base = original(&left);
        right.apply_sync(&Bundle::default(), &base).unwrap();
        left.write(None, |db| {
            record_progress(db, 1, "intermediate", "3")?;
            db.execute(
                "UPDATE events SET occurred_at_ms=1714694400000 WHERE event_id='intermediate'",
                [],
            )?;
            record_progress(db, 1, "finish-left", "9")?;
            add_note(db, 1, "thought-left", "本机感想")?;
            Ok((1, ()))
        })
        .unwrap();
        right
            .write(None, |db| {
                record_progress(db, 1, "finish-right", "9")?;
                add_note(db, 1, "thought-right", "备份感想")?;
                Ok((1, ()))
            })
            .unwrap();
        let local = left.export_sync().unwrap();
        let remote = right.export_sync().unwrap();
        let (_, conflicts) = Bundle::merge(&base, &local, &remote, &BTreeMap::new()).unwrap();
        assert_eq!(conflicts.len(), 1);
        let (merged, pending) = Bundle::merge(
            &base,
            &local,
            &remote,
            &BTreeMap::from([(conflicts[0].key.clone(), side)]),
        )
        .unwrap();
        assert!(pending.is_empty());
        left.apply_sync(&local, &merged).unwrap();
        let snapshot = left.snapshot().unwrap();
        assert_eq!(
            snapshot
                .db
                .query_row(
                    "SELECT count(*) FROM events WHERE event_id IN ('thought-left','thought-right','intermediate')",
                    [],
                    |row| row.get::<_, i64>(0)
                )
                .unwrap(),
            3
        );
        assert_eq!(
            snapshot
                .db
                .query_row(
                    "SELECT count(*) FROM events WHERE completion_kind IS NOT NULL",
                    [],
                    |row| row.get::<_, i64>(0)
                )
                .unwrap(),
            1
        );
    }
}
