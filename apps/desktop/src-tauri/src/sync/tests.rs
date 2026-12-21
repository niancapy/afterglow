use super::*;
use std::{
    sync::atomic::{AtomicBool, Ordering},
    thread::{self, JoinHandle},
    time::Duration,
};
use tiny_http::{Header, Response, Server};

struct Mock {
    url: String,
    stop: Arc<AtomicBool>,
    task: Option<JoinHandle<()>>,
    objects: Arc<Mutex<BTreeMap<String, Vec<u8>>>>,
    on_publish: Arc<Mutex<Option<Box<dyn FnOnce() + Send>>>>,
    image_bytes: Arc<Mutex<(usize, usize)>>,
}
impl Drop for Mock {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(task) = self.task.take() {
            task.join().unwrap();
        }
    }
}
impl Mock {
    fn new(s3: bool, conditions: bool) -> Self {
        let server = Server::http("127.0.0.1:0").unwrap();
        let url = format!("http://{}", server.server_addr());
        let objects = Arc::new(Mutex::new(BTreeMap::<String, Vec<u8>>::new()));
        let storage = objects.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let quit = stop.clone();
        let on_publish: Arc<Mutex<Option<Box<dyn FnOnce() + Send>>>> = Arc::default();
        let hook = on_publish.clone();
        let image_bytes = Arc::new(Mutex::new((0, 0)));
        let traffic = image_bytes.clone();
        let task = thread::spawn(move || {
            while !quit.load(Ordering::Acquire) {
                let Some(mut request) = server.recv_timeout(Duration::from_millis(20)).unwrap() else {
                    continue;
                };
                let mut body = Vec::new();
                request.as_reader().read_to_end(&mut body).unwrap();
                let header = |key: &str| {
                    request
                        .headers()
                        .iter()
                        .find(|value| value.field.as_str().as_str().eq_ignore_ascii_case(key))
                        .map(|value| value.value.as_str())
                };
                let path = request.url().to_owned();
                let image = path.contains("afterglow-asset-");
                let sent = body.len();
                let mut objects = storage.lock().unwrap();
                let existing = objects.get(&path);
                let tag = existing.map(|bytes| format!("\"{}\"", digest(bytes)));
                let mut data = Vec::new();
                let mut code = 200;
                let signed = || -> Option<bool> {
                    use hmac::{Hmac, KeyInit, Mac};
                    let hash = digest(&body);
                    let date = header("x-amz-date")?;
                    let day = date.get(..8)?;
                    let scope = format!("{day}/auto/s3/aws4_request");
                    let auth = header("Authorization")?.strip_prefix(&format!(
                        "AWS4-HMAC-SHA256 Credential=sample/{scope}, SignedHeaders="
                    ))?;
                    let (names, signature) = auth.split_once(", Signature=")?;
                    let mut headers = String::new();
                    for name in names.split(';') {
                        headers.push_str(&format!("{name}:{}\n", header(name)?.trim()));
                    }
                    let canonical = format!(
                        "{}\n{path}\n\n{headers}\n{names}\n{hash}",
                        request.method().as_str()
                    );
                    let to_sign = format!(
                        "AWS4-HMAC-SHA256\n{date}\n{scope}\n{}",
                        digest(canonical.as_bytes())
                    );
                    let mut key = b"AWS4synthetic".to_vec();
                    for value in [day, "auto", "s3", "aws4_request", &to_sign] {
                        let mut mac = Hmac::<Sha256>::new_from_slice(&key).ok()?;
                        mac.update(value.as_bytes());
                        key = mac.finalize().into_bytes().to_vec();
                    }
                    Some(
                        header("x-amz-content-sha256") == Some(hash.as_str())
                            && signature == key.iter().map(|byte| format!("{byte:02x}")).collect::<String>(),
                    )
                };
                if s3 && (signed() != Some(true) || !path.starts_with("/bucket/prefix/")) {
                    code = 403;
                } else {
                    match request.method().as_str() {
                        "MKCOL" => code = 201,
                        "GET" => match existing {
                            Some(_) if header("if-none-match").is_some() && header("if-none-match") == tag.as_deref() => code = 304,
                            Some(bytes) => data = bytes.clone(),
                            None => code = 404,
                        },
                        "PUT" => {
                            if conditions
                                && ((header("if-none-match") == Some("*") && existing.is_some())
                                    || header("if-match").is_some_and(|value| Some(value) != tag.as_deref()))
                            {
                                code = 412;
                            } else {
                                if path.ends_with(HEAD) {
                                    if let Some(action) = hook.lock().unwrap().take() {
                                        action();
                                    }
                                }
                                objects.insert(path, body);
                            }
                        }
                        "DELETE" => {
                            objects.remove(&path);
                        }
                        _ => code = 400,
                    }
                }
                if image {
                    let mut traffic = traffic.lock().unwrap();
                    traffic.0 += sent;
                    traffic.1 += data.len();
                }
                let mut response = Response::from_data(data).with_status_code(code);
                if let Some(tag) = tag {
                    response.add_header(Header::from_bytes("ETag", tag).unwrap());
                }
                request.respond(response).unwrap();
            }
        });
        Self {
            url,
            objects,
            stop,
            task: Some(task),
            on_publish,
            image_bytes,
        }
    }
    fn target(&self, s3: bool) -> Target {
        if s3 {
            Target::S3 {
                endpoint: self.url.clone(),
                bucket: "bucket".into(),
                region: "auto".into(),
                prefix: "prefix".into(),
                access_key_id: "sample".into(),
                path_style: true,
            }
        } else {
            Target::Webdav {
                url: self.url.clone(),
                path: "prefix".into(),
                username: String::new(),
            }
        }
    }
}

fn objects_contract(s3: bool) {
    let server = Mock::new(s3, true);
    let target = server.target(s3);
    let backend = target.backend("synthetic", Proxy::Direct).unwrap();
    backend.probe().unwrap();
    assert!(server.objects.lock().unwrap().is_empty());
    assert!(backend.fetch().unwrap().0.is_none());
    let data = Bundle::default();
    backend.publish(None, &data).unwrap();
    let (version, pulled) = backend.fetch().unwrap();
    assert_eq!(data, pulled);
    assert!(backend.publish(None, &data).is_err());
    assert!(backend.publish(Some("\"old\""), &data).is_err());
    backend.publish(version.as_deref(), &data).unwrap();
    let mut objects = server.objects.lock().unwrap();
    let snapshot = objects
        .iter_mut()
        .find(|(name, _)| name.ends_with(".json"))
        .unwrap();
    snapshot.1.push(b'X');
    drop(objects);
    assert!(backend.fetch().unwrap_err().contains("SHA-256"));
    let unsafe_server = Mock::new(s3, false);
    let target = unsafe_server.target(s3);
    let backend = target.backend("synthetic", Proxy::Direct).unwrap();
    assert!(backend.probe().unwrap_err().contains("条件写"));
    assert!(unsafe_server.objects.lock().unwrap().is_empty());
}
#[test]
fn webdav_reads_writes_and_rejects_unsafe_servers() {
    objects_contract(false);
}
#[test]
fn signed_s3_reads_writes_and_rejects_unsafe_servers() {
    objects_contract(true);
    let server = Mock::new(true, true);
    let target = server.target(true);
    assert!(
        target
            .backend("wrong-key", Proxy::Direct)
            .unwrap()
            .probe()
            .unwrap_err()
            .contains("认证")
    );
    assert!(server.objects.lock().unwrap().is_empty());
}

#[test]
fn webdav_and_s3_upgrade_legacy_then_transfer_zero_image_bytes_for_a_note() {
    use base64::{Engine, engine::general_purpose::STANDARD};
    for s3 in [false, true] {
        let server = Mock::new(s3, true);
        let target = server.target(s3);
        let device = tempfile::tempdir().unwrap();
        let checkpoint = device.path().join("device.json");
        let backend = || target.backend_with_cache("synthetic", Proxy::Direct, Some(&checkpoint)).unwrap();
        let raw = b"old image";
        let name = format!("{}.png", digest(raw));
        let assets = [(name.clone(), STANDARD.encode(raw))].into();
        let legacy = wire::from_parts(BTreeMap::new(), assets).unwrap();
        let prefix = if s3 { "/bucket/prefix" } else { "/prefix" };
        let image_path = format!("{prefix}/afterglow-asset-{name}");
        let head_path = format!("{prefix}/{HEAD}");
        let old = serde_json::to_vec(&(1, &legacy)).unwrap();
        let hash = digest(&old);
        let original = format!("{prefix}/afterglow-{hash}.json");
        server.objects.lock().unwrap().extend([(head_path.clone(), hash.into_bytes()), (original.clone(), old.clone())]);
        let first = backend();
        let (revision, pulled) = first.fetch_with(&legacy).unwrap();
        assert_eq!(legacy, pulled);
        first.publish(revision.as_deref(), &legacy).unwrap();
        assert_eq!(server.objects.lock().unwrap()[&original], old);
        assert_eq!(server.objects.lock().unwrap()[&image_path], raw);
        assert_eq!(server.image_bytes.lock().unwrap().0, raw.len());
        *server.image_bytes.lock().unwrap() = (0, 0);
        let next = wire::from_parts(
            [("entry".into(), serde_json::json!({"note":"new"}))].into(),
            wire::assets(&legacy).unwrap(),
        ).unwrap();
        let second = backend();
        let (revision, pulled) = second.fetch_with(&next).unwrap();
        assert_eq!(legacy, pulled);
        second.publish(revision.as_deref(), &next).unwrap();
        assert_eq!(*server.image_bytes.lock().unwrap(), (0, 0));
        assert_eq!(backend().fetch().unwrap().1, next);
        let committed = server.objects.lock().unwrap()[&head_path].clone();
        server.objects.lock().unwrap().insert(image_path.clone(), b"bad image".to_vec());
        assert!(backend().fetch_with(&next).unwrap_err().contains("SHA-256"));
        server.objects.lock().unwrap().remove(&image_path);
        assert!(backend().fetch_with(&next).unwrap_err().contains("缺少图片"));
        assert_eq!(server.objects.lock().unwrap()[&head_path], committed);
    }
}

#[test]
fn webdav_and_s3_upgrade_plain_images_to_encrypted_storage() {
    use base64::{Engine, engine::general_purpose::STANDARD};
    for s3 in [false, true] {
        let server = Mock::new(s3, true);
        let target = server.target(s3);
        let root = tempfile::tempdir().unwrap();
        let checkpoint = root.path().join("device.json");
        let raw = b"legacy image";
        let name = format!("{}.png", digest(raw));
        let bundle = wire::from_parts(
            BTreeMap::new(),
            [(name.clone(), STANDARD.encode(raw))].into(),
        )
        .unwrap();
        let prefix = if s3 { "/bucket/prefix" } else { "/prefix" };
        let old = serde_json::to_vec(&(1, &bundle)).unwrap();
        let hash = digest(&old);
        server.objects.lock().unwrap().extend([
            (format!("{prefix}/{HEAD}"), hash.clone().into_bytes()),
            (format!("{prefix}/afterglow-{hash}.json"), old),
            (format!("{prefix}/afterglow-asset-{name}"), raw.to_vec()),
        ]);
        let backend = target
            .backend_with_encryption(
                "synthetic",
                Some("sync-passphrase"),
                Proxy::Direct,
                Some(&checkpoint),
            )
            .unwrap();
        let (revision, pulled) = backend.fetch().unwrap();
        assert_eq!(pulled, bundle);
        assert!(backend.needs_migration());
        backend.publish(revision.as_deref(), &bundle).unwrap();
        let objects = server.objects.lock().unwrap();
        let hash = String::from_utf8(objects[&format!("{prefix}/{HEAD}")].clone()).unwrap();
        assert!(wire::encrypted(&objects[&format!("{prefix}/afterglow-{hash}.json")]));
        assert!(wire::encrypted(&objects[&format!("{prefix}/afterglow-asset-{name}")]));
        assert_eq!(
            wire::decode_asset(
                &name,
                &objects[&format!("{prefix}/afterglow-asset-{name}")],
                raw.len(),
                Some("sync-passphrase"),
            )
            .unwrap(),
            STANDARD.encode(raw)
        );
    }
}

fn git_target(dir: &Path) -> Target {
    Target::Git {
        url: dir.to_str().unwrap().into(),
        branch: "sync".into(),
        path: "personal/data".into(),
        username: String::new(),
        authenticated: false,
    }
}
#[test]
fn git_bare_sync_roundtrip_and_racing_writers() {
    let dir = tempfile::tempdir().unwrap();
    git2::Repository::init_bare(dir.path()).unwrap();
    let target = git_target(dir.path());
    let backend = target.backend("", Proxy::Direct).unwrap();
    backend.probe().unwrap();
    assert!(backend.fetch().unwrap().0.is_none());
    backend.publish(None, &Bundle::default()).unwrap();
    let first = target.backend("", Proxy::Direct).unwrap();
    let second = target.backend("", Proxy::Direct).unwrap();
    let (version, data) = first.fetch().unwrap();
    assert!(version.is_some());
    assert_eq!(second.fetch().unwrap().0, version);
    let local = tempfile::tempdir().unwrap();
    let lib = Library::new(local.path().into(), local.path().join("old"));
    book(&lib, "one");
    first
        .publish(version.as_deref(), &lib.export_sync().unwrap())
        .unwrap();
    assert!(second.publish(version.as_deref(), &data).is_err());
    assert_eq!(second.fetch().unwrap().1, lib.export_sync().unwrap());
}

#[test]
fn git_upgrades_inline_image_and_keeps_same_blob_after_new_note() {
    use base64::{Engine, engine::general_purpose::STANDARD};
    let remote = tempfile::tempdir().unwrap();
    let repo = git2::Repository::init_bare(remote.path()).unwrap();
    let target = git_target(remote.path());
    let local = tempfile::tempdir().unwrap();
    let checkpoint = local.path().join("device.json");
    let backend = || target.backend_with_cache("", Proxy::Direct, Some(&checkpoint)).unwrap();
    let raw = b"saved picture";
    let name = format!("{}.png", digest(raw));
    let original = wire::from_parts(BTreeMap::new(), [(name.clone(), STANDARD.encode(raw))].into()).unwrap();
    let inline = serde_json::to_vec(&(1, &original)).unwrap();
    let record_path = "personal/data/afterglow-v1.json";
    let image_path = format!("personal/data/afterglow-asset-{name}");
    let empty = repo.find_tree(repo.treebuilder(None).unwrap().write().unwrap()).unwrap();
    let legacy_tree = git2::build::TreeUpdateBuilder::new().upsert(record_path, repo.blob(&inline).unwrap(), git2::FileMode::Blob).create_updated(&repo,&empty).unwrap();
    let signature = git2::Signature::now("Test", "test@localhost.invalid").unwrap();
    let old = repo.commit(Some("refs/heads/sync"), &signature,&signature,"legacy", &repo.find_tree(legacy_tree).unwrap(), &[]).unwrap();
    let first = backend();
    let (revision,pulled) = first.fetch().unwrap();
    assert_eq!(original, pulled);
    let first_version = first.publish(revision.as_deref(), &original).unwrap();
    let next = wire::from_parts(
        [("work".into(), serde_json::json!({"note":"new"}))].into(),
        wire::assets(&original).unwrap(),
    ).unwrap();
    let second = backend();
    let (revision, pulled) = second.fetch().unwrap();
    assert_eq!(original,pulled);
    let second_version = second.publish(revision.as_deref(), &next).unwrap();
    let tree = |version:&str| repo.find_commit(git2::Oid::from_str(version).unwrap()).unwrap().tree().unwrap();
    let image = |version:&str| tree(version).get_path(Path::new(&image_path)).unwrap().id();
    assert_eq!(image(&first_version), image(&second_version));
    assert_ne!(tree(&first_version).get_path(Path::new(record_path)).unwrap().id(), tree(&second_version).get_path(Path::new(record_path)).unwrap().id());
    assert_eq!(repo.find_blob(image(&second_version)).unwrap().content(), raw);
    assert_eq!(repo.find_blob(tree(&old.to_string()).get_path(Path::new(record_path)).unwrap().id()).unwrap().content(), inline);
    assert_eq!(backend().fetch().unwrap().1, next);
}

#[test]
fn git_upgrades_plain_image_to_encrypted_storage() {
    use base64::{Engine, engine::general_purpose::STANDARD};
    let remote = tempfile::tempdir().unwrap();
    let repo = git2::Repository::init_bare(remote.path()).unwrap();
    let target = git_target(remote.path());
    let root = tempfile::tempdir().unwrap();
    let checkpoint = root.path().join("device.json");
    let raw = b"legacy image";
    let name = format!("{}.png", digest(raw));
    let bundle = wire::from_parts(
        BTreeMap::new(),
        [(name.clone(), STANDARD.encode(raw))].into(),
    )
    .unwrap();
    let inline = serde_json::to_vec(&(1, &bundle)).unwrap();
    let record_path = "personal/data/afterglow-v1.json";
    let image_path = format!("personal/data/afterglow-asset-{name}");
    let empty = repo.find_tree(repo.treebuilder(None).unwrap().write().unwrap()).unwrap();
    let legacy_tree = git2::build::TreeUpdateBuilder::new()
        .upsert(record_path, repo.blob(&inline).unwrap(), git2::FileMode::Blob)
        .upsert(image_path.as_str(), repo.blob(raw).unwrap(), git2::FileMode::Blob)
        .create_updated(&repo, &empty)
        .unwrap();
    let signature = git2::Signature::now("Test", "test@localhost.invalid").unwrap();
    repo.commit(
        Some("refs/heads/sync"),
        &signature,
        &signature,
        "legacy",
        &repo.find_tree(legacy_tree).unwrap(),
        &[],
    )
    .unwrap();
    let backend = target
        .backend_with_encryption(
            "",
            Some("sync-passphrase"),
            Proxy::Direct,
            Some(&checkpoint),
        )
        .unwrap();
    let (revision, pulled) = backend.fetch().unwrap();
    assert_eq!(pulled, bundle);
    assert!(backend.needs_migration());
    let version = backend.publish(revision.as_deref(), &bundle).unwrap();
    let tree = repo
        .find_commit(git2::Oid::from_str(&version).unwrap())
        .unwrap()
        .tree()
        .unwrap();
    let image = repo
        .find_blob(tree.get_path(std::path::Path::new(&image_path)).unwrap().id())
        .unwrap();
    assert!(wire::encrypted(image.content()));
    assert_eq!(backend.fetch().unwrap().1, bundle);
}
fn book(library: &Library, id: &str) {
    library
        .write(None, |db| {
            Ok((
                afterglow_store::collect_manual_wanted(db, id, "book", "同期")?,
                (),
            ))
        })
        .unwrap();
}

fn device(root: &Path, target: &Target) -> SettingsFile {
    let file = SettingsFile::sync_fixture(root);
    let _guard = lock(&file).unwrap();
    file.initialize().unwrap();
    file.persist_sync(&Saved {
        enabled: true,
        target: Some(target.clone()),
        encrypted: false,
        credential: None,
    })
    .unwrap();
    file
}

fn host(file: &SettingsFile) -> tauri::App<tauri::test::MockRuntime> {
    use tauri::Manager;
    let app = tauri::test::mock_app();
    app.manage(file.clone());
    app.manage(file.library());
    app.manage(Runtime::default());
    app
}

#[test]
fn cancelled_confirmation_cannot_publish_or_consume_a_new_preview() {
    use tauri::Manager;
    let server = Mock::new(false, true);
    let root = tempfile::tempdir().unwrap();
    let file = device(root.path(), &server.target(false));
    let app = host(&file);
    book(&file.library(), "local");
    let original = file.library().export_sync().unwrap();
    let run = || tauri::async_runtime::block_on(run_sync(app.state(), app.state(), app.state()));
    let resolve = |token: String, decision: Resolution| {
        tauri::async_runtime::block_on(resolve_sync(
            app.state(),
            app.state(),
            app.state(),
            token,
            decision,
        ))
    };
    let old = run().unwrap().preview.unwrap();
    resolve(old.clone(), Resolution::Cancel).unwrap();
    assert!(resolve(old.clone(), Resolution::All { side: Side::Local }).is_err());
    let current = run().unwrap().preview.unwrap();
    assert_ne!(current, old);
    assert!(resolve(old, Resolution::All { side: Side::Local }).is_err());
    assert_eq!(
        get_sync_status(app.state(), app.state()).unwrap().preview,
        Some(current.clone())
    );
    assert!(server.objects.lock().unwrap().is_empty());
    assert_eq!(file.library().export_sync().unwrap(), original);
    resolve(current, Resolution::All { side: Side::Local }).unwrap();
}

#[test]
fn missing_remote_manifest_with_baseline_is_rejected_without_success_time() {
    use tauri::Manager;
    let server = Mock::new(false, true);
    let target = server.target(false);
    let root = tempfile::tempdir().unwrap();
    let file = device(root.path(), &target);
    let app = host(&file);
    let run = || tauri::async_runtime::block_on(run_sync(app.state(), app.state(), app.state()));
    book(&file.library(), "local");
    let original = file.library().export_sync().unwrap();
    let token = run().unwrap().preview.unwrap();
    let synced = tauri::async_runtime::block_on(resolve_sync(
        app.state(), app.state(), app.state(), token, Resolution::All { side: Side::Local },
    )).unwrap();
    assert_eq!(synced.phase, "success");
    let baseline = checkpoint(&file, &target).unwrap();
    assert!(baseline.is_file());
    fs::remove_file(baseline.with_extension("time")).unwrap();
    let manifest = format!("/prefix/{HEAD}");
    assert!(server.objects.lock().unwrap().remove(&manifest).is_some());

    assert_eq!(run().err().as_deref(), Some("远端同步清单消失，请核对目标并恢复清单"));
    assert_eq!(file.library().export_sync().unwrap(), original);
    assert!(!server.objects.lock().unwrap().contains_key(&manifest));
}

#[test]
fn restart_after_publish_requires_reconfirmation_of_concurrent_delete_and_edit() {
    use tauri::Manager;
    let server = Mock::new(false, true);
    let target = server.target(false);
    let root = tempfile::tempdir().unwrap();
    let file = device(root.path(), &target);
    let run = |app: &tauri::App<tauri::test::MockRuntime>| {
        tauri::async_runtime::block_on(run_sync(app.state(), app.state(), app.state()))
    };
    let app = host(&file);
    run(&app).unwrap();
    book(&file.library(), "deleted");
    book(&file.library(), "edited");
    let library = file.library();
    let original = library.export_sync().unwrap();
    *server.on_publish.lock().unwrap() = Some(Box::new(move || {
        library
            .write(None, |db| {
                db.execute("DELETE FROM works WHERE work_id=1", [])?;
                Ok((1, ()))
            })
            .unwrap();
        library
            .write(None, |db| {
                db.execute("UPDATE works SET title='changed' WHERE work_id=2", [])?;
                Ok((2, ()))
            })
            .unwrap();
    }));
    assert!(run(&app).is_err());
    drop(app);
    let changed = file.library().export_sync().unwrap();
    let (version, remote) = target.backend("", Proxy::Direct).unwrap().fetch().unwrap();
    let path = checkpoint(&file, &target).unwrap().with_extension("pending");
    let pending: Pending = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(pending.local, original);
    assert_eq!(pending.merged, remote);
    assert_eq!(pending.published_version, version);
    let reopened = host(&file);
    let preview = run(&reopened).unwrap();
    assert_eq!(preview.conflicts.len(), 2);
    assert!(preview.conflicts.iter().any(|work| work.local.is_none()));
    assert_eq!(file.library().export_sync().unwrap(), changed);
    assert_eq!(
        target.backend("", Proxy::Direct).unwrap().fetch().unwrap().1,
        original
    );
    tauri::async_runtime::block_on(resolve_sync(
        reopened.state(),
        reopened.state(),
        reopened.state(),
        preview.preview.unwrap(),
        Resolution::All { side: Side::Local },
    ))
    .unwrap();
    assert_eq!(file.library().export_sync().unwrap(), changed);
    assert_eq!(
        target.backend("", Proxy::Direct).unwrap().fetch().unwrap().1,
        changed
    );
    assert!(!path.exists());
}

#[test]
fn restarted_host_reports_pending_sync_with_previous_success_time() {
    use tauri::Manager;
    let server = Mock::new(false, true);
    let target = server.target(false);
    let root = tempfile::tempdir().unwrap();
    let file = device(root.path(), &target);
    let app = host(&file);
    let first = tauri::async_runtime::block_on(run_sync(app.state(), app.state(), app.state())).unwrap();
    assert_eq!(first.phase, "success");
    let previous_success = first.last_success_ms.unwrap();

    let publisher = device(&root.path().join("publisher"), &target);
    book(&publisher.library(), "remote-new");
    let backend = target.backend("", Proxy::Direct).unwrap();
    let version = backend.fetch().unwrap().0;
    backend.publish(version.as_deref(), &publisher.library().export_sync().unwrap()).unwrap();
    book(&file.library(), "second-sync");
    let baseline = checkpoint(&file, &target).unwrap();
    *server.on_publish.lock().unwrap() = Some(Box::new(move || {
        fs::rename(&baseline, baseline.with_extension("backup")).unwrap();
        fs::create_dir(&baseline).unwrap();
    }));
    let failed = tauri::async_runtime::block_on(run_sync(app.state(), app.state(), app.state())).unwrap();
    assert_eq!(failed.local_applied, Some(true));
    drop(app);

    let reopened = host(&file);
    let status = get_sync_status(reopened.state(), reopened.state()).unwrap();
    assert_eq!(status.phase, "error");
    assert_eq!(status.message.as_deref(), Some("上次同步未完成，请重试"));
    assert_eq!(status.last_success_ms, Some(previous_success));
    assert_eq!(status.local_applied, None);
    let visible: bool = file.library().snapshot().unwrap().db.query_row(
        "SELECT EXISTS(SELECT 1 FROM works WHERE creation_request_id='remote-new')", [], |row| row.get(0)
    ).unwrap();
    assert!(visible);
}

#[test]
#[cfg(windows)]
fn blocked_pending_removal_keeps_last_success_before_and_after_restart() {
    use std::os::windows::fs::OpenOptionsExt;
    use tauri::Manager;
    let server = Mock::new(false, true);
    let target = server.target(false);
    let root = tempfile::tempdir().unwrap();
    let file = device(root.path(), &target);
    let app = host(&file);
    let first = tauri::async_runtime::block_on(run_sync(app.state(), app.state(), app.state())).unwrap();
    let previous = first.last_success_ms.unwrap();
    book(&file.library(), "second");
    let failed = synchronize_with_commit(&file, &file.library(), None, |pending, time| {
        let _deny_delete = fs::OpenOptions::new().read(true).share_mode(1 | 2).open(pending)?;
        assert_eq!(fs::read_to_string(time)?, previous.to_string());
        fs::rename(pending, time)
    }).unwrap();
    assert_eq!(failed.phase, "error");
    assert_eq!(failed.last_success_ms, Some(previous));
    assert_eq!(failed.local_applied, Some(true));
    assert!(failed.message.unwrap().contains("提交同步完成时间失败"));
    drop(app);
    let reopened = host(&file);
    let state = get_sync_status(reopened.state(), reopened.state()).unwrap();
    assert_eq!(state.phase, "error");
    assert_eq!(state.last_success_ms, Some(previous));
    let retry = tauri::async_runtime::block_on(run_sync(reopened.state(), reopened.state(), reopened.state())).unwrap();
    assert_eq!(retry.phase, "success");
    assert!(retry.last_success_ms.unwrap() > previous);
}

#[test]
fn pull_reports_applied_result_when_final_timestamp_cannot_be_saved() {
    use tauri::Manager;
    let server = Mock::new(false, true);
    let target = server.target(false);
    let root = tempfile::tempdir().unwrap();
    let publisher = device(&root.path().join("source"), &target);
    book(&publisher.library(), "remote");
    let remote = publisher.library().export_sync().unwrap();
    target
        .backend("", Proxy::Direct)
        .unwrap()
        .publish(None, &remote)
        .unwrap();
    let file = device(&root.path().join("destination"), &target);
    let app = host(&file);
    let preview = tauri::async_runtime::block_on(run_sync(app.state(), app.state(), app.state()))
        .unwrap()
        .preview
        .unwrap();
    let time_path = checkpoint(&file, &target).unwrap().with_extension("time");
    fs::create_dir(&time_path).unwrap();
    let status = tauri::async_runtime::block_on(resolve_sync(
        app.state(),
        app.state(),
        app.state(),
        preview,
        Resolution::All { side: Side::Remote },
    ))
    .unwrap();
    assert_eq!(status.phase, "error");
    assert_eq!(status.local_applied, Some(true));
    assert!(status.message.unwrap().contains("已应用"));
    assert_eq!(
        get_sync_status(app.state(), app.state()).unwrap().local_applied,
        Some(true)
    );
    assert_eq!(file.library().export_sync().unwrap(), remote);
    fs::remove_dir(time_path).unwrap();
    assert_eq!(
        tauri::async_runtime::block_on(run_sync(app.state(), app.state(), app.state()))
            .unwrap()
            .phase,
        "success"
    );
}

#[test]
fn two_devices_preview_reopen_conflict_and_cancel() {
    let server = Mock::new(false, true);
    let target = server.target(false);
    let root = tempfile::tempdir().unwrap();
    let device = |name: &str| {
        let file = SettingsFile::sync_fixture(&root.path().join(name));
        let _lock = lock(&file).unwrap();
        file.initialize().unwrap();
        file.persist_sync(&Saved {
            enabled: true,
            target: Some(target.clone()),
            encrypted: false,
            credential: None,
        })
        .unwrap();
        file
    };
    let first = device("first");
    let other = device("second");
    book(&first.library(), "shared");
    for file in [&first, &other] {
        let library = file.library();
        let preview = synchronize(file, &library, None).unwrap();
        assert_eq!(preview.phase, "preview");
        let done = synchronize(
            file,
            &library,
            Some((
                preview.preview.unwrap(),
                Resolution::Select {
                    choices: BTreeMap::new(),
                },
            )),
        )
        .unwrap();
        assert_eq!(done.phase, "success");
    }
    let edit = |file: &SettingsFile, title: &str| {
        file.library()
            .write(None, |db| {
                db.execute("UPDATE works SET title=?1", [title])?;
                Ok((1, ()))
            })
            .unwrap();
    };
    edit(&first, "first");
    edit(&other, "other");
    synchronize(&first, &first.library(), None).unwrap();
    let preview = synchronize(&other, &other.library(), None).unwrap();
    assert_eq!(preview.conflicts.len(), 1);
    let token = preview.preview.unwrap();
    let before = other.library().export_sync().unwrap();
    let cancelled = synchronize(
        &other,
        &other.library(),
        Some((token.clone(), Resolution::Cancel)),
    )
    .unwrap();
    assert_eq!(cancelled.phase, "ready");
    assert_eq!(before, other.library().export_sync().unwrap());
    edit(&other, "updated");
    assert!(
        synchronize(
            &other,
            &other.library(),
            Some((token, Resolution::All { side: Side::Remote }))
        )
        .is_err()
    );
    let preview = synchronize(&other, &other.library(), None).unwrap();
    let choices = preview
        .conflicts
        .into_iter()
        .map(|item| (item.key, Side::Remote))
        .collect();
    synchronize(
        &other,
        &other.library(),
        Some((preview.preview.unwrap(), Resolution::Select { choices })),
    )
    .unwrap();
    assert_eq!(
        first.library().export_sync().unwrap(),
        other.library().export_sync().unwrap()
    );
}

#[test]
fn credentials_are_target_bound_and_errors_are_redacted() {
    let first = Target::Webdav {
        url: "https://one.invalid".into(),
        username: "test".into(),
        path: "library".into(),
    };
    let mut saved = Saved {
        enabled: true,
        target: Some(first.clone()),
        encrypted: false,
        credential: Some(uuid::Uuid::new_v4().to_string()),
    };
    let entry = saved.entry().unwrap();
    let marker = "afterglow-test-synthetic";
    entry.set_password(marker).unwrap();
    let result = (|| -> Result<()> {
        assert_eq!(saved.remote_secret(&first, None)?, marker);
        let next = Target::Webdav {
            url: "https://other.invalid".into(),
            username: "test".into(),
            path: "library".into(),
        };
        assert!(saved.remote_secret(&next, None).is_err());
        assert!(!serde_json::to_string(&saved).unwrap().contains(marker));
        assert!(
            !serde_json::to_string(&saved.clone().public())
                .unwrap()
                .contains(marker)
        );
        let invalid = Target::Webdav {
            url: format!("https://test:{marker}@example.invalid"),
            username: String::new(),
            path: String::new(),
        };
        assert!(!invalid.validate().unwrap_err().contains(marker));
        saved.target = Some(next);
        assert!(saved.entry()?.get_password().is_err());
        Ok(())
    })();
    entry.delete_credential().unwrap();
    result.unwrap();
}
