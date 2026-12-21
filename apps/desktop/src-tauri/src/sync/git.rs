use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use git2::{
    Cred, Direction, FetchOptions, Oid, ProxyOptions, PushOptions, RemoteCallbacks, RemoteRedirect,
    Repository, build::TreeUpdateBuilder,
};
use std::cell::Cell;
use std::path::Path;

pub(super) struct Git<'a> {
    repo: Repository,
    _temporary: Option<tempfile::TempDir>,
    url: String,
    username: &'a str,
    secret: &'a str,
    reference: String,
    file: String,
    proxy: Proxy,
}

fn git_error(error: git2::Error) -> String {
    match error.code() {
        git2::ErrorCode::Auth => "Git 认证失败",
        git2::ErrorCode::NotFastForward => "Git 分支已改变，请重新同步",
        _ => "Git 请求失败，请检查权限、网络和分支版本",
    }
    .into()
}

impl<'a> Git<'a> {
    pub fn new(target: &'a Target, secret: &'a str, proxy: Proxy, cache: Option<&Path>) -> Result<Self> {
        let Target::Git {
            url,
            branch,
            path,
            username,
            ..
        } = target
        else {
            return Err("Git 配置无效".into());
        };
        let temporary = if cache.is_none() { Some(tempfile::tempdir().map_err(|_| "缓存目录不可用")?) } else { None };
        let directory = match cache {
            Some(path) => path.with_extension("git"),
            None => temporary.as_ref().unwrap().path().to_owned(),
        };
        let repo = Repository::init_bare(directory).map_err(git_error)?;
        let file = segments(path)?
            .into_iter()
            .chain(Some("afterglow-v1.json".into()))
            .collect::<Vec<_>>()
            .join("/");
        Ok(Self {
            repo,
            _temporary: temporary,
            url: crate::user_path(url)?.into_os_string().into_string().map_err(|_| "仓库路径无效")?,
            username,
            secret,
            reference: format!("refs/heads/{branch}"),
            file,
            proxy,
        })
    }
    fn callbacks(&self) -> RemoteCallbacks<'_> {
        let mut callbacks = RemoteCallbacks::new();
        let mut attempted = false;
        callbacks.credentials(move |address, _, _| {
            if attempted || address != self.url || self.secret.is_empty() {
                return Err(git2::Error::from_str("认证失败"));
            }
            attempted = true;
            Cred::userpass_plaintext(
                if self.username.is_empty() {
                    "oauth2"
                } else {
                    self.username
                },
                self.secret,
            )
        });
        callbacks
    }
    fn route(&self) -> ProxyOptions<'_> {
        let mut route = ProxyOptions::new();
        match self.proxy {
            Proxy::System => {
                route.auto();
            }
            Proxy::Custom { ip, port } => {
                route.url(&format!("http://{}", std::net::SocketAddr::new(ip, port.get())));
            }
            Proxy::Direct => (),
        };
        route
    }
    fn version(&self) -> Result<Option<Oid>> {
        let mut remote = self.repo.remote_anonymous(&self.url).map_err(git_error)?;
        let conn = remote
            .connect_auth(Direction::Fetch, Some(self.callbacks()), Some(self.route()))
            .map_err(git_error)?;
        Ok(conn
            .list()
            .map_err(git_error)?
            .iter()
            .find(|entry| entry.name() == self.reference)
            .map(|entry| entry.oid()))
    }
}

impl Backend for Git<'_> {
    fn probe(&self) -> Result<()> {
        self.version().map(|_| ())
    }
    fn fetch_with(&self, _: &Bundle) -> Result<(Option<String>, Bundle)> {
        let Some(oid) = self.version()? else {
            return Ok((None, Bundle::default()));
        };
        let over_limit = Cell::new(false);
        let mut callbacks = self.callbacks();
        callbacks.transfer_progress(|progress| {
            over_limit.set(progress.received_bytes() > LIMIT * 4);
            !over_limit.get()
        });
        let mut opts = FetchOptions::new();
        opts.remote_callbacks(callbacks)
            .proxy_options(self.route())
            .follow_redirects(RemoteRedirect::None);
        self.repo
            .remote_anonymous(&self.url)
            .map_err(git_error)?
            .fetch(
                &[&format!("{}:refs/afterglow/read", self.reference)],
                Some(&mut opts),
                None,
            )
            .map_err(|error| if over_limit.get() {
                "Git 本次拉取的仓库对象（含分支历史）超过 256 MiB，请使用较小的独立仓库".into()
            } else { git_error(error) })?;
        let commit = self.repo.find_commit(oid).map_err(git_error)?;
        let tree = commit.tree().map_err(git_error)?;
        let entry = match tree.get_path(Path::new(&self.file)) {
            Ok(entry) => entry,
            Err(error) if error.code() == git2::ErrorCode::NotFound => {
                return Ok((Some(format!("init:{oid}")), Bundle::default()));
            }
            Err(error) => return Err(git_error(error)),
        };
        let store = self.repo.odb().map_err(git_error)?;
        if store.read_header(entry.id()).map_err(git_error)?.0 > LIMIT {
            return Err("远端记录清单或旧版快照超过 64 MiB".into());
        }
        let blob = self.repo.find_blob(entry.id()).map_err(git_error)?;
        let bundle = decode(blob.content(), |name, length| {
            let path = Path::new(&self.file).with_file_name(format!("afterglow-asset-{name}"));
            let entry = tree.get_path(&path).map_err(|_| "远端快照缺少图片")?;
            if store.read_header(entry.id()).map_err(git_error)?.0 != length {
                return Err("远端图片大小与清单不符".into());
            }
            let blob = self.repo.find_blob(entry.id()).map_err(git_error)?;
            wire::verify(name, blob.content(), length)?;
            Ok(STANDARD.encode(blob.content()))
        })?;
        Ok((Some(oid.to_string()), bundle))
    }
    fn publish(&self, expected: Option<&str>, bundle: &Bundle) -> Result<String> {
        let old = expected
            .map(|value| Oid::from_str(value.strip_prefix("init:").unwrap_or(value)))
            .transpose()
            .map_err(git_error)?;
        if self.version()? != old {
            return Err("Git 分支已改变，请重新同步".into());
        }
        let parent = old
            .map(|oid| self.repo.find_commit(oid))
            .transpose()
            .map_err(git_error)?;
        let tree = match &parent {
            Some(commit) => commit.tree().map_err(git_error)?,
            None => self
                .repo
                .find_tree(
                    self.repo
                        .treebuilder(None)
                        .and_then(|tree| tree.write())
                        .map_err(git_error)?,
                )
                .map_err(git_error)?,
        };
        let blob = self.repo.blob(&encode(bundle)?).map_err(git_error)?;
        let mut updates = TreeUpdateBuilder::new();
        updates.upsert(self.file.as_str(), blob, git2::FileMode::Blob);
        for (name, content) in wire::assets(bundle)? {
            let raw = wire::raw(&name, &content)?;
            let path = Path::new(&self.file).with_file_name(format!("afterglow-asset-{name}"));
            let id = self.repo.blob(&raw).map_err(git_error)?;
            match tree.get_path(&path) {
                Ok(entry) if entry.id() == id => continue,
                Ok(_) => return Err("远端已有同名但内容不同的图片".into()),
                Err(error) if error.code() == git2::ErrorCode::NotFound => (),
                Err(error) => return Err(git_error(error)),
            }
            updates.upsert(path, id, git2::FileMode::Blob);
        }
        let updated = updates
            .create_updated(&self.repo, &tree)
            .map_err(git_error)?;
        let signature = git2::Signature::now("Afterglow", "sync@localhost.invalid").map_err(git_error)?;
        let published = self
            .repo
            .commit(
                Some("refs/heads/afterglow-send"),
                &signature,
                &signature,
                "Sync collection",
                &self.repo.find_tree(updated).map_err(git_error)?,
                &parent.iter().collect::<Vec<_>>(),
            )
            .map_err(git_error)?;
        let mut callbacks = self.callbacks();
        callbacks.push_update_reference(|_, status| {
            if status.is_some() {
                Err(git2::Error::from_str("拒绝推送"))
            } else {
                Ok(())
            }
        });
        callbacks.push_negotiation(move |updates| {
            if updates
                .iter()
                .any(|update| update.src() != old.unwrap_or(Oid::ZERO_SHA1))
            {
                Err(git2::Error::from_str("远端已改变"))
            } else {
                Ok(())
            }
        });
        let mut opts = PushOptions::new();
        opts.remote_callbacks(callbacks)
            .proxy_options(self.route())
            .follow_redirects(RemoteRedirect::None);
        self.repo
            .remote_anonymous(&self.url)
            .map_err(git_error)?
            .push(
                &[&format!("refs/heads/afterglow-send:{}", self.reference)],
                Some(&mut opts),
            )
            .map_err(git_error)?;
        Ok(published.to_string())
    }
}
