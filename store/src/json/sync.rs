use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeSet;

#[path = "backup.rs"]
mod backup;
#[path = "merge.rs"]
mod merge;
pub use backup::BackupPreview;

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Bundle {
    #[serde(deserialize_with = "read_canonical_works")]
    works: BTreeMap<String, Value>,
    assets: BTreeMap<String, String>,
}

impl Bundle {
    pub fn works(&self) -> &BTreeMap<String, Value> {
        &self.works
    }

    pub fn assets(&self) -> &BTreeMap<String, String> {
        &self.assets
    }

    pub fn from_parts(
        mut works: BTreeMap<String, Value>,
        assets: BTreeMap<String, String>,
    ) -> Self {
        for doc in works.values_mut() {
            sort_game_rounds(doc);
        }
        Self { works, assets }
    }
}

fn sort_game_rounds(doc: &mut Value) {
    if let Some(rows) = doc
        .pointer_mut("/game/rounds")
        .and_then(Value::as_array_mut)
    {
        rows.sort_by_key(|row| row["round_id"].as_i64());
    }
}

fn read_canonical_works<'de, D: serde::Deserializer<'de>>(
    input: D,
) -> std::result::Result<BTreeMap<String, Value>, D::Error> {
    let mut works = BTreeMap::<String, Value>::deserialize(input)?;
    for doc in works.values_mut() {
        sort_game_rounds(doc);
    }
    Ok(works)
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    Local,
    Remote,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Conflict {
    pub key: String,
    pub local: Option<WorkSummary>,
    pub remote: Option<WorkSummary>,
    pub label: String,
    pub local_value: String,
    pub remote_value: String,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkSummary {
    title: String,
    event_count: usize,
    round_count: usize,
    latest_event_ms: Option<i64>,
    last_note: Option<String>,
}

fn summary(doc: &Value) -> Result<WorkSummary> {
    let events = records(doc, "events")?;
    Ok(WorkSummary {
        title: doc["work"]["title"].as_str().ok_or("缺少标题")?.to_owned(),
        event_count: events.len(),
        round_count: records(doc, "rounds")?.len(),
        latest_event_ms: events
            .iter()
            .filter_map(|event| event["submitted_at_ms"].as_i64())
            .max(),
        last_note: events
            .iter()
            .rev()
            .find_map(|event| event["note_text"].as_str())
            .map(str::to_owned),
    })
}

pub(super) fn identity(doc: &Value) -> Result<String> {
    let work = &doc["work"];
    if let Some(request) = work["creation_request_id"].as_str() {
        return Ok(serde_json::to_string(&[request])?);
    }
    let parts = ["source_id", "category", "external_id"].map(|field| work[field].as_str());
    if parts.contains(&None) {
        return Err("缺少作品身份".into());
    }
    Ok(serde_json::to_string(&parts)?)
}

fn remap(doc: &mut Value, work: i64, rounds: &BTreeMap<i64, i64>) -> Result<()> {
    doc["work"]["work_id"] = work.into();
    for path in [
        "/rounds",
        "/events",
        "/game/rounds",
        "/game/events",
        "/game/requests",
    ] {
        if let Some(rows) = doc.pointer_mut(path).and_then(Value::as_array_mut) {
            for row in rows {
                for field in [
                    "/round_id",
                    "/replaced_round_id",
                    "/payload_json/round/round_id",
                ] {
                    if let Some(value) = row.pointer_mut(field).filter(|value| !value.is_null()) {
                        *value = (*rounds
                            .get(&value.as_i64().ok_or("轮次格式无效")?)
                            .ok_or("轮次引用无效")?)
                        .into();
                    }
                }
            }
        }
    }
    Ok(())
}

fn records<'a>(doc: &'a Value, field: &str) -> Result<&'a Vec<Value>> {
    doc[field].as_array().ok_or_else(|| "收藏结构无效".into())
}
fn integer(row: &Value, field: &str) -> Result<i64> {
    row[field].as_i64().ok_or_else(|| "收藏编号无效".into())
}

impl Bundle {
    pub fn work_count(&self) -> usize {
        self.works.len()
    }
    pub fn merge(
        base: &Self,
        local: &Self,
        remote: &Self,
        choices: &BTreeMap<String, Side>,
    ) -> Result<(Self, Vec<Conflict>)> {
        Self::merge_with_base(Some(base), local, remote, choices)
    }

    pub fn merge_with_base(
        base: Option<&Self>,
        local: &Self,
        remote: &Self,
        choices: &BTreeMap<String, Side>,
    ) -> Result<(Self, Vec<Conflict>)> {
        let keys: BTreeSet<_> = base
            .into_iter()
            .flat_map(|bundle| bundle.works.keys())
            .chain(local.works.keys())
            .chain(remote.works.keys())
            .collect();
        let mut result = Self::default();
        let mut conflicts = Vec::new();
        for key in keys {
            let before = base.and_then(|bundle| bundle.works.get(key));
            let left = local.works.get(key);
            let right = remote.works.get(key);
            let merged;
            let picked = if left == right || (base.is_some() && right == before) {
                left
            } else if base.is_some() && left == before {
                right
            } else if let Some((left, right)) = left.zip(right) {
                merged = merge::work(key, before, left, right, choices, &mut conflicts)?;
                Some(&merged)
            } else if let Some(side) = choices.get(key) {
                match side {
                    Side::Local => left,
                    Side::Remote => right,
                }
            } else {
                conflicts.push(Conflict {
                    key: key.clone(),
                    local: left.map(summary).transpose()?,
                    remote: right.map(summary).transpose()?,
                    label: "收藏的删除与保留".into(),
                    local_value: if left.is_some() {
                        "保留收藏"
                    } else {
                        "删除收藏"
                    }
                    .into(),
                    remote_value: if right.is_some() {
                        "保留收藏"
                    } else {
                        "删除收藏"
                    }
                    .into(),
                });
                continue;
            };
            if let Some(doc) = picked {
                result.works.insert(key.clone(), doc.clone());
                for asset in records(doc, "assets")? {
                    let file = asset["file"].as_str().ok_or("资源名称无效")?;
                    let content = local
                        .assets
                        .get(file)
                        .or_else(|| remote.assets.get(file))
                        .ok_or("缺少资源")?;
                    result.assets.insert(file.to_owned(), content.clone());
                }
            }
        }
        Ok((result, conflicts))
    }
}

#[derive(Default)]
pub struct ImportPlan {
    pub added: usize,
    pub identical: usize,
    pub updated: usize,
    pub conflicts: Vec<Conflict>,
}

impl ImportPlan {
    pub fn merge(
        self,
        local: &Bundle,
        incoming: Bundle,
        choices: BTreeMap<String, Side>,
    ) -> Result<Bundle> {
        let (result, conflicts) = Bundle::merge(&Bundle::default(), local, &incoming, &choices)?;
        if !conflicts.is_empty() {
            return Err("请为每个冲突选择版本".into());
        }
        Ok(result)
    }
}

impl Bundle {
    pub fn plan_import(&self, incoming: &Self) -> Result<ImportPlan> {
        let mut plan = ImportPlan::default();
        let (merged, conflicts) = Self::merge(&Bundle::default(), self, incoming, &BTreeMap::new())?;
        for (key, remote) in &incoming.works {
            match self.works.get(key) {
                None => plan.added += 1,
                Some(local) if local == remote => plan.identical += 1,
                Some(local) if !conflicts.iter().any(|item| item.key == *key)
                    && merged.works.get(key) == Some(local) => plan.identical += 1,
                Some(_) => plan.updated += 1,
            }
        }
        plan.updated = plan.updated.saturating_sub(conflicts.len());
        plan.conflicts = conflicts;
        Ok(plan)
    }
}

type Ids = BTreeMap<String, (i64, BTreeMap<String, i64>)>;

fn start_ids(doc: &Value) -> Result<BTreeMap<String, i64>> {
    records(doc, "events")?
        .iter()
        .filter(|event| matches!(event["kind"].as_str(), Some("start" | "restart")))
        .map(|event| {
            Ok((
                event["event_id"].as_str().ok_or("无效起始事件")?.to_owned(),
                integer(event, "round_id")?,
            ))
        })
        .collect()
}

impl Library {
    pub fn sync_inventory(&self) -> Result<(BTreeMap<String, Value>, BTreeMap<String, usize>)> {
        let _lock = self.lock()?;
        let snapshot = self.load_with(None, codec::decode_catalog)?;
        if !snapshot.issues.is_empty() {
            return Err(snapshot.issues.join("\n").into());
        }
        let mut works = BTreeMap::new();
        let mut assets = BTreeMap::new();
        for id in ids(&snapshot.db)? {
            let mut doc: Value = serde_json::from_slice(&codec::encode_catalog(&snapshot.db, id)?)?;
            for asset in records(&doc, "assets")? {
                let name = asset["file"].as_str().ok_or("资源名称无效")?;
                if !assets.contains_key(name) {
                    assets.insert(
                        name.to_owned(),
                        fs::metadata(blob_path(&self.root, name)?)?
                            .len()
                            .try_into()?,
                    );
                }
            }
            normalize_work(&mut doc)?;
            works.insert(identity(&doc)?, doc);
        }
        Ok((works, assets))
    }

    fn export_locked(&self) -> Result<(Bundle, Ids)> {
        let snapshot = self.load(None)?;
        Self::export_snapshot(&snapshot, &self.root)
    }

    fn export_snapshot(snapshot: &Snapshot, root: &Path) -> Result<(Bundle, Ids)> {
        if !snapshot.issues.is_empty() {
            return Err(snapshot.issues.join("\n").into());
        }
        let mut bundle = Bundle::default();
        let mut mapping = Ids::new();
        for id in ids(&snapshot.db)? {
            let mut doc: Value = serde_json::from_slice(&codec::encode(&snapshot.db, id, root)?)?;
            let key = identity(&doc)?;
            mapping.insert(key.clone(), (id, start_ids(&doc)?));
            normalize_work(&mut doc)?;
            bundle.works.insert(key, doc);
        }
        for name in codec::asset_names(&snapshot.db, None)? {
            bundle.assets.insert(
                name.clone(),
                STANDARD.encode(fs::read(blob_path(root, &name)?)?),
            );
        }
        Ok((bundle, mapping))
    }

    pub fn export_sync(&self) -> Result<Bundle> {
        let _lock = self.lock()?;
        Ok(self.export_locked()?.0)
    }

    /// Freeze the import target and its contents under the same library lock.
    pub fn export_sync_with_id(&self) -> Result<(String, Bundle)> {
        let _lock = self.lock()?;
        Ok((self.library_id_locked()?, self.export_locked()?.0))
    }

    pub fn sync_library_id(&self) -> Result<String> {
        let _lock = self.lock()?;
        self.library_id_locked()
    }

    fn library_id_locked(&self) -> Result<String> {
        let bytes = fs::read(self.root.join("library.json"))?;
        Ok(serde_json::from_slice::<Manifest>(
            bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes),
        )?
        .library_id)
    }

    fn stage_sync(&self, bundle: &Bundle, mapping: &Ids) -> Result<tempfile::TempDir> {
        const REPEATED_ASSET_LIMIT: usize = 64 * 1024 * 1024;
        let mut references = BTreeMap::new();
        for doc in bundle.works.values() {
            for asset in records(doc, "assets")? {
                let file = asset["file"].as_str().ok_or("资源名称无效")?;
                *references.entry(file).or_insert(0usize) += 1;
            }
        }
        let stage = tempfile::Builder::new()
            .prefix(".afterglow-sync-")
            .tempdir_in(&self.root)?;
        let root = stage.path();
        fs::create_dir(root.join("works"))?;
        fs::create_dir(root.join("assets"))?;
        let mut remaining = REPEATED_ASSET_LIMIT;
        for (name, data) in &bundle.assets {
            let count = references.remove(name.as_str()).ok_or("存在未引用资源")?;
            let bytes = STANDARD.decode(data)?;
            remaining = bytes
                .len()
                .checked_mul(count - 1)
                .and_then(|extra| remaining.checked_sub(extra))
                .ok_or("快照中重复引用的资源额外占用超过 64 MiB")?;
            if name.split('.').next() != Some(&digest(&bytes)) {
                return Err("资源 SHA-256 校验失败".into());
            }
            publish_asset(root, name, &bytes)?;
        }
        if !references.is_empty() {
            return Err("缺少资源".into());
        }
        let mut db = crate::prepare(Connection::open_in_memory()?)?;
        let mut max_work = mapping.values().map(|item| item.0).max().unwrap_or(0);
        let mut max_round = mapping
            .values()
            .flat_map(|item| item.1.values().copied())
            .max()
            .unwrap_or(0);
        fn allocate(max: &mut i64) -> Result<i64> {
            *max = max.checked_add(1).ok_or("标识耗尽")?;
            Ok(*max)
        }
        for (key, doc) in &bundle.works {
            if &identity(doc)? != key {
                return Err("跨库作品身份不符".into());
            }
            let mut doc = doc.clone();
            let existing = mapping.get(key);
            let work = match existing {
                Some(item) => item.0,
                None => allocate(&mut max_work)?,
            };
            let mut rounds = BTreeMap::new();
            for (start, canonical) in start_ids(&doc)? {
                let id = match existing.and_then(|item| item.1.get(&start)) {
                    Some(id) => *id,
                    None => allocate(&mut max_round)?,
                };
                rounds.insert(canonical, id);
            }
            remap(&mut doc, work, &rounds)?;
            let bytes = serde_json::to_vec_pretty(&doc)?;
            codec::decode(&mut db, work, root, &bytes)?;
            atomic_write(&root.join("works").join(format!("{work}.json")), &bytes)?;
        }
        if codec::asset_names(&db, None)? != bundle.assets.keys().cloned().collect() {
            return Err("存在未引用资源".into());
        }
        Ok(stage)
    }

    pub fn validate_sync(&self, bundle: &Bundle) -> Result<()> {
        let _lock = self.lock()?;
        self.stage_sync(bundle, &Ids::new())?;
        Ok(())
    }

    pub fn apply_sync(&self, expected: &Bundle, next: &Bundle) -> Result<ApplyOutcome> {
        let _lock = self.lock()?;
        self.apply_locked(expected, next, || Ok(()))
    }

    pub fn apply_import(&self, id: &str, expected: &Bundle, next: &Bundle) -> Result<ApplyOutcome> {
        let _lock = self.lock()?;
        if id != self.library_id_locked()? {
            return Err("个人库已切换，请重新选择备份".into());
        }
        self.apply_locked(expected, next, || Ok(()))
    }

    fn apply_locked(
        &self,
        expected: &Bundle,
        next: &Bundle,
        recheck: impl FnOnce() -> Result<()>,
    ) -> Result<ApplyOutcome> {
        let (current, mapping) = self.export_locked()?;
        if &current != expected {
            return Err(CONFLICT.into());
        }
        if expected == next {
            recheck()?;
            return Ok(ApplyOutcome::Complete);
        }
        let stage = self.stage_sync(next, &mapping)?;
        for name in next.assets.keys() {
            publish_asset(&self.root, name, &fs::read(blob_path(stage.path(), name)?)?)?;
        }
        if self.export_locked()?.0 != current {
            return Err(CONFLICT.into());
        }
        let token = stage.path().file_name().unwrap().to_str().unwrap();
        let journal = self.root.join("sync-journal");
        let backup = stage.path().join("previous");
        fs::create_dir(&backup)?;
        fs::create_dir(backup.join("assets"))?;
        atomic_write(
            &backup.join("library.json"),
            &fs::read(self.root.join("library.json"))?,
        )?;
        for (name, content) in &current.assets {
            publish_asset(&backup, name, &STANDARD.decode(content)?)?;
        }
        let pending = stage.path().join("journal");
        let record = SwitchJournal {
            stage: token.to_owned(),
            original: works_digest(&self.root.join("works"))?,
            expected: works_digest(&stage.path().join("works"))?,
        };
        recheck()?;
        atomic_write(&pending, &serde_json::to_vec(&record)?)?;
        durable_move(&pending, &journal)?;
        let works = self.root.join("works");
        let stage = stage.keep();
        let replaced = (|| -> Result<()> {
            durable_move(&works, &backup.join("works"))?;
            let previous = Library::new(backup.clone(), self.legacy.clone());
            if previous.export_locked()?.0 != current {
                return Err(CONFLICT.into());
            }
            durable_move(&stage.join("works"), &works)?;
            Ok(())
        })();
        let cleanup = recover(&self.root);
        if replaced.is_ok() && cleanup.is_err() {
            return Ok(ApplyOutcome::NeedsRecovery);
        }
        cleanup?;
        replaced?;
        Ok(ApplyOutcome::Complete)
    }
}

pub enum ApplyOutcome {
    Complete,
    NeedsRecovery,
}

pub(super) fn normalize_work(doc: &mut Value) -> Result<()> {
    let canonical = records(doc, "rounds")?
        .iter()
        .map(|row| Ok((integer(row, "round_id")?, integer(row, "round_order")?)))
        .collect::<Result<_>>()?;
    remap(doc, 1, &canonical)?;
    sort_game_rounds(doc);
    Ok(())
}

#[derive(Serialize, Deserialize)]
struct SwitchJournal {
    stage: String,
    original: String,
    expected: String,
}

fn works_digest(directory: &Path) -> Result<String> {
    safe_path(directory)?;
    let mut files = BTreeMap::new();
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let path = entry.path();
        safe_path(&path)?;
        if !entry.file_type()?.is_file() {
            return Err("作品目录包含未知条目".into());
        }
        files.insert(
            entry
                .file_name()
                .into_string()
                .map_err(|_| "作品文件名无效")?,
            digest(&fs::read(path)?),
        );
    }
    Ok(digest(&serde_json::to_vec(&files)?))
}

#[cfg(windows)]
fn durable_move(from: &Path, to: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{MOVEFILE_WRITE_THROUGH, MoveFileExW};
    let wide = |path: &Path| {
        path.as_os_str()
            .encode_wide()
            .chain(Some(0))
            .collect::<Vec<_>>()
    };
    if unsafe {
        MoveFileExW(
            wide(from).as_ptr(),
            wide(to).as_ptr(),
            MOVEFILE_WRITE_THROUGH,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}
#[cfg(not(windows))]
fn durable_move(from: &Path, to: &Path) -> io::Result<()> {
    fs::rename(from, to)?;
    File::open(from.parent().unwrap())?.sync_all()?;
    File::open(to.parent().unwrap())?.sync_all()
}

pub(super) fn recover(root: &Path) -> Result<()> {
    let journal = root.join("sync-journal");
    safe_path(&journal)?;
    let token = match fs::read_to_string(&journal) {
        Ok(token) => token,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    let record: Option<SwitchJournal> = if token.starts_with('{') {
        Some(serde_json::from_str(&token)?)
    } else {
        None
    };
    let token = record
        .as_ref()
        .map_or(token.as_str(), |record| record.stage.as_str());
    if !token
        .strip_prefix(".afterglow-sync-")
        .is_some_and(|suffix| {
            !suffix.is_empty() && suffix.bytes().all(|byte| byte.is_ascii_alphanumeric())
        })
    {
        return Err("同步恢复日志无效".into());
    }
    let stage = root.join(token);
    let backup = stage.join("previous");
    let works = root.join("works");
    for path in [&stage, &backup, &works] {
        safe_path(path)?;
    }
    let previous = backup.join("works");
    safe_path(&previous)?;
    let staged = stage.join("works");
    safe_path(&staged)?;
    if !works.try_exists()? {
        if let Some(record) = record.as_ref() {
            if works_digest(&previous)? != record.original {
                return Err("恢复备份与日志不符，已保留日志与备份".into());
            }
        }
        durable_move(&previous, &works)?;
    } else if previous.try_exists()? {
        if staged.try_exists()?
            || record.as_ref().map(|record| record.expected.as_str())
                != Some(works_digest(&works)?.as_str())
        {
            return Err("恢复时作品目录与预期不符，已保留日志与备份，请核对后恢复".into());
        }
    } else if let Some(record) = record {
        if works_digest(&works)? != record.original {
            return Err("恢复时原作品目录已改变，已保留日志与备份".into());
        }
    }
    fs::remove_file(journal)?;
    Ok(())
}
