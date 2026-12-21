use super::*;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupPreview {
    pub token: String,
    pub added_works: usize,
    pub matched_works: usize,
    pub added_events: usize,
    pub duplicate_events: usize,
    pub conflicts: Vec<Conflict>,
}

fn fingerprint(snapshot: &Snapshot) -> Result<String> {
    if !snapshot.issues.is_empty() {
        return Err(snapshot.issues.join("\n").into());
    }
    Ok(digest(&serde_json::to_vec(&(
        &snapshot.manifest,
        &snapshot.revisions,
    ))?))
}

impl Library {
    fn read_backup(&self, source: &Path) -> Result<(Snapshot, Snapshot, String)> {
        safe_path(source)?;
        let source = source.canonicalize()?;
        let target = self.root.canonicalize()?;
        if source == target {
            return Err("请选择另一份收藏备份".into());
        }
        safe_path(&source.join("library.json"))?;
        let assets = source.join("assets");
        safe_path(&assets)?;
        if !assets.is_dir() {
            return Err("缺少备份目录 assets/".into());
        }
        let backup = Library::new(source.clone(), PathBuf::new()).load(None)?;
        let local = self.load(None)?;
        let token = digest(&serde_json::to_vec(&(
            source,
            target,
            fingerprint(&local)?,
            fingerprint(&backup)?,
        ))?);
        Ok((local, backup, token))
    }

    fn backup_bundles(&self, source: &Path) -> Result<(Bundle, Bundle, String)> {
        let (local, backup, token) = self.read_backup(source)?;
        let stage = tempfile::tempdir()?;
        fs::create_dir(stage.path().join("assets"))?;
        Ok((
            Self::export_snapshot(&local, &self.root)?.0,
            Self::export_snapshot(&backup, stage.path())?.0,
            token,
        ))
    }

    pub fn preview_backup(&self, source: &Path) -> Result<BackupPreview> {
        let _lock = self.lock()?;
        let (local, backup, token) = self.backup_bundles(source)?;
        let (merged, conflicts) =
            Bundle::merge(&Bundle::default(), &local, &backup, &BTreeMap::new())?;
        if conflicts.is_empty() {
            self.stage_sync(&merged, &Ids::new())?;
        }
        let mut result = BackupPreview {
            token,
            added_works: 0,
            matched_works: 0,
            added_events: 0,
            duplicate_events: 0,
            conflicts,
        };
        for (key, doc) in &backup.works {
            let local_ids: BTreeSet<_> = match local.works.get(key) {
                Some(existing) => {
                    result.matched_works += 1;
                    records(existing, "events")?
                        .iter()
                        .map(|row| row["event_id"].as_str().unwrap())
                        .collect()
                }
                None => {
                    result.added_works += 1;
                    BTreeSet::new()
                }
            };
            for row in records(doc, "events")? {
                if local_ids.contains(row["event_id"].as_str().unwrap()) {
                    result.duplicate_events += 1;
                } else {
                    result.added_events += 1;
                }
            }
        }
        Ok(result)
    }

    pub fn apply_backup(
        &self,
        source: &Path,
        token: &str,
        choices: &BTreeMap<String, Side>,
    ) -> Result<ApplyOutcome> {
        let _lock = self.lock()?;
        let (local, backup, current) = self.backup_bundles(source)?;
        let stale = "STALE_STATE：收藏或备份已改变，请重新预览";
        if token != current {
            return Err(stale.into());
        }
        let (merged, pending) = Bundle::merge(&Bundle::default(), &local, &backup, choices)?;
        if !pending.is_empty() {
            return Err(format!(
                "请为以下冲突选择版本：{}",
                pending
                    .iter()
                    .map(|item| item.label.as_str())
                    .collect::<Vec<_>>()
                    .join("、")
            )
            .into());
        }
        self.apply_locked(&local, &merged, || {
            if self.read_backup(source)?.2 != token {
                return Err(stale.into());
            }
            Ok(())
        })
    }
}
