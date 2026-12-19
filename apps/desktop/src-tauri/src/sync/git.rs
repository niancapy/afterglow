use super::*;
use git2::{
    Cred, Direction, FetchOptions, Oid, ProxyOptions, PushOptions, RemoteCallbacks, RemoteRedirect,
    Repository, build::TreeUpdateBuilder,
};
use std::path::Path;

pub(super) struct Git<'a> {
    repo: Repository,
    _cache: tempfile::TempDir,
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
    pub fn new(target: &'a Target, secret: &'a str, proxy: Proxy) -> Result<Self> {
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
        let cache = tempfile::tempdir().map_err(|_| "缓存目录不可用")?;
        let repo = Repository::init_bare(cache.path()).map_err(git_error)?;
        let file = segments(path)?
            .into_iter()
            .chain(Some("afterglow-v1.json".into()))
            .collect::<Vec<_>>()
            .join("/");
        Ok(Self {
            repo,
            _cache: cache,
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
        callbacks.transfer_progress(|progress| progress.received_bytes() <= LIMIT * 4);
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
    fn fetch(&self) -> Result<(Option<String>, Bundle)> {
        let Some(oid) = self.version()? else {
            return Ok((None, Bundle::default()));
        };
        let mut opts = FetchOptions::new();
        opts.remote_callbacks(self.callbacks())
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
            .map_err(git_error)?;
        let commit = self.repo.find_commit(oid).map_err(git_error)?;
        let tree = commit.tree().map_err(git_error)?;
        let entry = match tree.get_path(Path::new(&self.file)) {
            Ok(entry) => entry,
            Err(error) if error.code() == git2::ErrorCode::NotFound => {
                return Ok((Some(format!("init:{oid}")), Bundle::default()));
            }
            Err(error) => return Err(git_error(error)),
        };
        let blob = self.repo.find_blob(entry.id()).map_err(git_error)?;
        Ok((Some(oid.to_string()), decode(blob.content())?))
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
        let updated = TreeUpdateBuilder::new()
            .upsert(self.file.as_str(), blob, git2::FileMode::Blob)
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
