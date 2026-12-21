use afterglow_store::{Result, json::Library, record_progress};
use serde_json::json;
use std::{env, fs, path::Path, time::Instant};

fn seed(root: &Path) -> Result<()> {
    fs::create_dir(root)?;
    fs::create_dir(root.join("works"))?;
    fs::create_dir(root.join("assets"))?;
    fs::write(
        root.join("settings.json"),
        br#"{"disabledSources":{"book":["bangumi","douban","weread"]}}"#,
    )?;
    fs::write(
        root.join("library.json"),
        br#"{"version":1,"library_id":"00000000000000000000000000000001"}"#,
    )?;
    for work_id in 1..=1000 {
        let events: Vec<_> = (1..=10).map(|order| json!({
            "event_id":format!("fixture-{work_id}-{order}"),"round_id":work_id,"event_order":order,
            "kind":if order == 1 {"start"} else {"progress"},"time_precision":"instant",
            "occurred_at_ms":1704067200000_i64 + order,"submitted_at_ms":1704067200000_i64 + order,
            "position_scaled":(order > 1).then_some((order-1)*10)
        })).collect();
        let document = json!({"format_version":1,"work":{
            "work_id":work_id,"category":"book","title":format!("性能样本 {work_id:04}"),
            "creation_request_id":format!("manual-{work_id}"),"created_at_ms":1704067200000_i64 + work_id
        },"rounds":[{"round_id":work_id,"round_order":1,"outcome":"open","progress_mode":"ongoing","unit_label":"章"}],
            "events":events,"assets":[]});
        fs::write(
            root.join(format!("works/{work_id}.json")),
            serde_json::to_vec_pretty(&document)?,
        )?;
    }
    Ok(())
}

fn main() -> Result<()> {
    if let Some(path) = env::args_os().nth(1) {
        return seed(Path::new(&path));
    }
    let directory = tempfile::tempdir()?;
    let root = directory.path().join("library");
    seed(&root)?;
    let library = Library::new(root.clone(), directory.path().join("absent.sqlite3"));
    let mut samples = [Vec::new(), Vec::new(), Vec::new()];
    for work_id in 1..=20 {
        let start = Instant::now();
        let catalog = library.catalog()?;
        samples[0].push(start.elapsed().as_secs_f64() * 1000.0);
        assert!(catalog.issues.is_empty(), "{:?}", catalog.issues);
        let counts = catalog.db.query_row(
            "SELECT (SELECT count(*) FROM works),(SELECT count(*) FROM events)",
            [],
            |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)),
        )?;
        assert_eq!(counts, (1000, 10000));
        drop(catalog);
        let start = Instant::now();
        let detail = library.work_snapshot(work_id)?;
        samples[1].push(start.elapsed().as_secs_f64() * 1000.0);
        let revision = detail.revision(work_id).unwrap();
        let path = root.join(format!("works/{work_id}.json"));
        let original = fs::read(&path)?;
        let start = Instant::now();
        library.write(Some((work_id, revision)), |db| {
            record_progress(db, work_id, "perf-save", "10")?;
            Ok((work_id, ()))
        })?;
        samples[2].push(start.elapsed().as_secs_f64() * 1000.0);
        let saved = library.work_snapshot(work_id)?;
        assert_eq!(
            saved.db.query_row(
                "SELECT position_scaled FROM events WHERE event_id='perf-save'",
                [],
                |row| row.get::<_, i64>(0)
            )?,
            100
        );
        fs::write(path, original)?;
        eprintln!(
            "{work_id:02}: {:.2} {:.2} {:.2}",
            samples[0].last().unwrap(),
            samples[1].last().unwrap(),
            samples[2].last().unwrap()
        );
    }
    for (label, mut values) in ["catalog", "work_snapshot", "write_progress"]
        .into_iter()
        .zip(samples)
    {
        values.sort_by(f64::total_cmp);
        println!(
            "{label}: n=20 P50={:.2} ms P95={:.2} ms",
            values[9], values[18]
        );
    }
    Ok(())
}
