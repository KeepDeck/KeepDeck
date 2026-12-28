//! Each scope owns an unlisted, private .oauth directory. A single mutex
//! fences file changes against refresh completions. No network IO under it.
mod recovery;
use super::login::McpLoginResult;
use super::oauth::{self, Credentials, Error};
use crate::domain::account::{update, Effect, Entry, Event, Original, Status};
use keepdeck_fs::{require_safe, write_atomic_mode};
use keepdeck_fsm_runtime::step;
use recovery::Intent;
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, ts_rs::TS)]
#[ts(export, export_to = "mcp/")]
#[serde(rename_all = "camelCase")]
pub enum McpAccountState {
    SignedOut,
    SignedIn,
    Expired,
    MoreAccess,
}

#[derive(Clone, Default)]
pub struct Accounts {
    root: Option<PathBuf>,
    inner: Arc<Mutex<Registry>>,
}

#[derive(Default)]
struct Registry {
    pending: BTreeMap<String, Pending>,
    active: BTreeMap<PathBuf, Arc<Grant>>,
}

struct Pending {
    original: Original,
    dir: PathBuf,
    url: String,
    previous: Option<String>,
    credentials: Credentials,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Stored {
    #[serde(default)]
    status: Status,
    url: String,
    credentials: Credentials,
}

#[derive(Default)]
struct Grant {
    closed: CancellationToken,
    status: Mutex<Status>,
    refresh: tokio::sync::Mutex<()>,
}

impl Grant {
    fn send(&self, event: Event) {
        for Effect::Close in step(&mut *self.status.lock().unwrap(), event, update) {
            self.closed.cancel();
        }
    }
}

#[derive(Clone)]
pub struct Access {
    accounts: Accounts,
    path: PathBuf,
    grant: Arc<Grant>,
}

pub fn directory(root: &Path, workspace: Option<&str>) -> io::Result<PathBuf> {
    match workspace {
        None => Ok(root.join("global")),
        Some(ws) => {
            require_safe(ws, "workspace id").map_err(io::Error::other)?;
            Ok(root.join("ws").join(ws))
        }
    }
}

fn path(dir: &Path, id: &str) -> io::Result<PathBuf> {
    let uuid = Uuid::parse_str(id).map_err(|_| invalid())?;
    if uuid.to_string() != id {
        return Err(invalid());
    }
    Ok(dir.join(".oauth").join(id))
}

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, "mcp_oauth_invalid")
}

fn read(path: &Path) -> Result<Stored, Error> {
    let bytes = fs::read(path).map_err(|_| Error::Expired)?;
    serde_json::from_slice(&bytes).map_err(|_| Error::Expired)
}

fn write(path: &Path, stored: &Stored) -> io::Result<()> {
    let bytes = serde_json::to_vec(stored).map_err(|_| invalid())?;
    write_atomic_mode(path, &bytes, Some(0o600))
}

fn entry(dir: &Path, name: &str) -> io::Result<Option<Entry>> {
    require_safe(name, "server name").map_err(io::Error::other)?;
    match fs::read(dir.join(format!("{name}.json"))) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes).ok()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn revoke(stored: Stored) {
    if let Ok(runtime) = tokio::runtime::Handle::try_current() {
        runtime.spawn(async move { oauth::revoke(&stored.url, stored.credentials).await });
    }
}

impl Accounts {
    pub fn new(root: Option<PathBuf>) -> Self {
        Self {
            root,
            ..Default::default()
        }
    }

    fn dir(&self, workspace: Option<&str>) -> Result<PathBuf, Error> {
        directory(self.root.as_deref().ok_or(Error::Unavailable)?, workspace)
            .map_err(|_| Error::Invalid)
    }

    pub fn summary(&self, workspace: Option<&str>, content: &str) -> Option<McpAccountState> {
        let row: Entry = serde_json::from_str(content).ok()?;
        let id = row.oauth.as_deref()?;
        if id == "signed-out" {
            return Some(McpAccountState::SignedOut);
        }
        Some(match self.status(workspace, &row.url, id) {
            McpLoginResult::Account {
                expired: false,
                extra,
                ..
            } if extra.is_empty() => McpAccountState::SignedIn,
            McpLoginResult::Account { expired: false, .. } => McpAccountState::MoreAccess,
            _ => McpAccountState::Expired,
        })
    }

    pub fn status(&self, workspace: Option<&str>, url: &str, id: &str) -> McpLoginResult {
        let Ok(dir) = self.dir(workspace) else {
            return McpLoginResult::Invalid;
        };
        let Ok(file) = path(&dir, id) else {
            return McpLoginResult::Expired;
        };
        let state = self.inner.lock().unwrap();
        let account = |credentials: &Credentials, expired, extra| McpLoginResult::Account {
            id: id.into(),
            granted: credentials.scopes(),
            extra,
            expired,
        };
        if let Some(pending) = state.pending.get(id) {
            if pending.dir == dir && pending.url == url {
                return account(&pending.credentials, false, vec![]);
            }
            return McpLoginResult::Expired;
        }
        let Ok(stored) = read(&file) else {
            return McpLoginResult::Expired;
        };
        if stored.url != url {
            return McpLoginResult::Expired;
        }
        let status = state
            .active
            .get(&file)
            .map(|g| g.status.lock().unwrap().clone())
            .unwrap_or(stored.status);
        match status {
            Status::More(extra) => account(&stored.credentials, false, extra),
            Status::Ready => account(&stored.credentials, false, vec![]),
            _ => account(&stored.credentials, true, vec![]),
        }
    }

    pub(crate) fn original(
        &self,
        workspace: Option<&str>,
        name: Option<&str>,
    ) -> Result<Original, Error> {
        let Some(name) = name else {
            return Ok(Original::New);
        };
        require_safe(name, "server name").map_err(|_| Error::Invalid)?;
        let dir = self.dir(workspace)?;
        let _guard = self.inner.lock().unwrap();
        let bytes = fs::read(dir.join(format!("{name}.json"))).map_err(|_| Error::Unavailable)?;
        Ok(Original::Existing {
            name: name.into(),
            bytes,
        })
    }

    pub fn rename(
        &self,
        dir: &Path,
        from: &str,
        to: &str,
        publish: impl FnOnce() -> io::Result<()>,
    ) -> io::Result<()> {
        require_safe(from, "server name").map_err(io::Error::other)?;
        let mut state = self.inner.lock().unwrap();
        for pending in state.pending.values().filter(|pending| pending.dir == dir) {
            if let Original::Existing { name, bytes } = &pending.original {
                if name == from && &fs::read(dir.join(format!("{from}.json")))? != bytes {
                    return Err(invalid());
                }
            }
        }
        publish()?;
        for pending in state
            .pending
            .values_mut()
            .filter(|pending| pending.dir == dir)
        {
            if let Original::Existing { name, .. } = &mut pending.original {
                if name == from {
                    *name = to.into();
                }
            }
        }
        Ok(())
    }

    pub(crate) fn stage_from(
        &self,
        workspace: Option<&str>,
        url: String,
        previous: Option<String>,
        credentials: Credentials,
        original: Original,
    ) -> Result<String, Error> {
        let dir = self.dir(workspace)?;
        let id = Uuid::new_v4().to_string();
        self.inner.lock().unwrap().pending.insert(
            id.clone(),
            Pending {
                original,
                dir,
                url,
                previous,
                credentials,
            },
        );
        Ok(id)
    }

    pub fn discard(&self, id: &str) {
        if let Some(pending) = self.inner.lock().unwrap().pending.remove(id) {
            revoke(Stored {
                status: Status::Ready,
                url: pending.url,
                credentials: pending.credentials,
            });
        }
    }

    /// The caller holds the library write gate. Only a human can attach a
    /// freshly staged credential. A failed write leaves the old grant live.
    pub fn commit(
        &self,
        dir: &Path,
        name: &str,
        content: Option<&str>,
        agent: bool,
        publish: impl FnOnce() -> io::Result<()>,
    ) -> io::Result<()> {
        let mut state = self.inner.lock().unwrap();
        let current = entry(dir, name)?;
        let old = current.as_ref().and_then(|row| row.oauth.as_deref());
        let next = content.and_then(|s| serde_json::from_str::<Entry>(s).ok());
        let new = next.as_ref().and_then(|row| row.oauth.as_deref());
        if agent && (new.is_some() || (old.is_some() && content.is_some())) {
            return Err(invalid());
        }
        let mut created = None;
        if let Some(id) = new {
            let row = next.as_ref().ok_or_else(invalid)?;
            if !row.matches(id, &row.url) {
                return Err(invalid());
            }
            if id == "signed-out" {
                if old.is_none() {
                    return Err(invalid());
                }
            } else if old == new {
                if current.as_ref().is_none_or(|old| old.url != row.url) {
                    return Err(invalid());
                }
            } else {
                let pending = state.pending.get(id).ok_or_else(invalid)?;
                let bytes = match fs::read(dir.join(format!("{name}.json"))) {
                    Ok(bytes) => Some(bytes),
                    Err(e) if e.kind() == io::ErrorKind::NotFound => None,
                    Err(e) => return Err(e),
                };
                if !pending.original.matches(name, bytes.as_deref())
                    || pending.dir != dir
                    || pending.url != row.url
                    || pending.previous.as_deref() != old
                {
                    return Err(invalid());
                }
                created = Some(Intent::stage(
                    dir,
                    id,
                    name,
                    bytes.as_deref(),
                    &Stored {
                        status: Status::Ready,
                        url: pending.url.clone(),
                        credentials: pending.credentials.clone(),
                    },
                )?);
            }
        }
        let retiring = match (current.as_ref(), old) {
            (Some(row), Some(id)) if old != new && id != "signed-out" => {
                Intent::retire(dir, id, name, content, row).map(Some)
            }
            _ => Ok(None),
        };
        if let Err(error) = publish() {
            if let Some(intent) = created {
                intent.rollback(dir);
            }
            if let Ok(Some(intent)) = retiring {
                intent.clear(dir);
            }
            return Err(error);
        }
        if let Some(intent) = created {
            intent.clear(dir);
        }
        if old != new {
            if let Some(id) = new {
                state.pending.remove(id);
            }
            if let Some(file) = old.and_then(|id| path(dir, id).ok()) {
                if let Some(grant) = state.active.remove(&file) {
                    grant.send(Event::Remove);
                }
            }
            match retiring {
                Ok(None) => {}
                Err(_) => {
                    log::warn!("mcp: account cleanup skipped, token revocation not attempted")
                }
                Ok(Some(intent)) => {
                    match recovery::snapshot(dir).and_then(|rows| intent.finish(dir, &rows)) {
                        Ok(Some(stored)) => revoke(stored),
                        Ok(None) => {}
                        Err(_) => log::warn!(
                            "mcp: account cleanup deferred, token revocation not attempted"
                        ),
                    }
                }
            }
        }
        Ok(())
    }

    /// Called only with the library gate held. Boot may overlap a new login.
    /// A damaged scope must never hold up recovery in other workspaces.
    pub fn recover(&self, live: &[String]) {
        let state = self.inner.lock().unwrap();
        for workspace in std::iter::once(None).chain(live.iter().map(|id| Some(id.as_str()))) {
            let Ok(dir) = self.dir(workspace) else {
                continue;
            };
            if state.pending.values().any(|p| p.dir == dir)
                || state.active.keys().any(|file| file.starts_with(&dir))
            {
                continue;
            }
            if let Err(error) = recovery::sweep(&dir) {
                if error.kind() != io::ErrorKind::NotFound {
                    log::warn!("mcp: skipping uncertain account recovery");
                }
            }
        }
    }

    /// Closing a workspace only withdraws local access. Its files may have
    /// been copied from another scope, including the revocation endpoint.
    pub fn forget(&self, dir: &Path, remove: impl FnOnce() -> io::Result<()>) -> io::Result<()> {
        let mut state = self.inner.lock().unwrap();
        state.pending.retain(|_, pending| pending.dir != dir);
        state.active.retain(|file, grant| {
            if file.starts_with(dir) {
                grant.send(Event::Remove);
                return false;
            }
            true
        });
        remove()
    }

    pub fn access(
        &self,
        workspace: Option<&str>,
        name: &str,
        url: &str,
        id: &str,
        headers: &BTreeMap<String, String>,
    ) -> Result<Access, Error> {
        let dir = self.dir(workspace)?;
        let file = path(&dir, id).map_err(|_| Error::Invalid)?;
        let mut state = self.inner.lock().unwrap();
        let row = entry(&dir, name)
            .map_err(|_| Error::Unavailable)?
            .ok_or(Error::Expired)?;
        let stored = read(&file)?;
        if !row.matches(id, url)
            || row.headers != *headers
            || stored.url != url
            || matches!(stored.status, Status::Expired | Status::Closed)
        {
            return Err(Error::Expired);
        }
        let grant = state
            .active
            .entry(file.clone())
            .or_insert_with(|| {
                // A refresh or status update can replace the grant inode.
                // Settle its publication first while its identity still matches.
                if Intent::published(&dir, id).is_err() {
                    log::warn!("mcp: account publication marker left untouched");
                }
                Arc::new(Grant {
                    status: Mutex::new(stored.status),
                    ..Default::default()
                })
            })
            .clone();
        Ok(Access {
            accounts: self.clone(),
            path: file,
            grant,
        })
    }
}

impl Access {
    pub fn additional_scopes(&self) -> Vec<String> {
        match &*self.grant.status.lock().unwrap() {
            Status::More(extra) => extra.clone(),
            _ => Vec::new(),
        }
    }

    pub fn closed(&self) -> CancellationToken {
        self.grant.closed.clone()
    }

    pub fn refused(&self, extra: Option<Vec<String>>) {
        let _guard = self.accounts.inner.lock().unwrap();
        self.record_refusal(extra);
    }

    fn record_refusal(&self, extra: Option<Vec<String>>) {
        if self.grant.closed.is_cancelled() {
            return;
        }
        self.grant.send(Event::Refused(extra));
        if let Ok(mut stored) = read(&self.path) {
            stored.status = self.grant.status.lock().unwrap().clone();
            if write(&self.path, &stored).is_err() {
                log::warn!("mcp: could not persist account status");
            }
        }
    }

    pub async fn token(&self) -> Result<String, Error> {
        let _only_refresh = self.grant.refresh.lock().await;
        let mut stored = {
            let _guard = self.accounts.inner.lock().unwrap();
            if self.grant.closed.is_cancelled() {
                return Err(Error::Expired);
            }
            read(&self.path)?
        };
        let before = serde_json::to_vec(&stored).map_err(|_| Error::Invalid)?;
        let result = oauth::token(&stored.url, &mut stored.credentials).await;
        let _guard = self.accounts.inner.lock().unwrap();
        if self.grant.closed.is_cancelled() || !self.path.is_file() {
            return Err(Error::Expired);
        }
        if result == Err(Error::Expired) {
            self.record_refusal(None);
        }
        let token = result?;
        stored.status = self.grant.status.lock().unwrap().clone();
        if serde_json::to_vec(&stored).map_err(|_| Error::Invalid)? != before {
            write(&self.path, &stored).map_err(|_| Error::Unavailable)?;
        }
        Ok(token)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    pub(super) const URL: &str = "https://example.org/mcp";
    pub(super) fn credentials() -> Credentials {
        serde_json::from_value(json!({
            "server": URL, "resource": URL,
            "metadata": {"issuer":"https://example.org","authorization_endpoint":"https://example.org/auth","token_endpoint":"https://example.org/token"},
            "stored": {"issuer":"https://example.org","client_id":"test","granted_scopes":["read"],
            "token_response":{"access_token":"fake-token","token_type":"Bearer"}}
        })).unwrap()
    }

    #[test]
    fn first_sign_in_cannot_overwrite_a_concurrently_replaced_entry() {
        let home = tempfile::tempdir().unwrap();
        let accounts = Accounts::new(Some(home.path().into()));
        let dir = directory(home.path(), None).unwrap();
        fs::create_dir(&dir).unwrap();
        let row = dir.join("s.json");
        fs::write(
            &row,
            br#"{"transport":"http","url":"https://example.org/mcp"}"#,
        )
        .unwrap();
        let original = accounts.original(None, Some("s")).unwrap();
        fs::write(&row, br#"{"transport":"stdio","command":"other"}"#).unwrap();
        let id = accounts
            .stage_from(None, URL.into(), None, credentials(), original)
            .unwrap();
        let body = json!({"transport":"http","url":URL,"oauth":id}).to_string();
        assert!(accounts.rename(&dir, "s", "t", || panic!()).is_err());
        assert!(accounts
            .commit(&dir, "s", Some(&body), false, || panic!())
            .is_err());
        assert!(!path(&dir, &id).unwrap().exists());
    }

    #[test]
    fn only_a_committed_login_is_usable_and_rename_keeps_it() {
        let home = tempfile::tempdir().unwrap();
        let accounts = Accounts::new(Some(home.path().into()));
        let dir = directory(home.path(), Some("w")).unwrap();
        let id = accounts
            .stage_from(Some("w"), URL.into(), None, credentials(), Original::New)
            .unwrap();
        let body = json!({"transport":"http","url":URL,"oauth":id}).to_string();
        let file = path(&dir, &id).unwrap();
        let server = dir.join("s.json");
        let commit =
            |agent| accounts.commit(&dir, "s", Some(&body), agent, || fs::write(&server, &body));
        assert!(!file.exists());
        assert!(commit(true).is_err());
        assert!(accounts
            .commit(&dir, "s", Some(&body), false, || Err(invalid()))
            .is_err());
        assert!(!file.exists());
        commit(false).unwrap();
        assert!(!fs::read_to_string(&server).unwrap().contains("fake-token"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&file).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        let access = |ws, name, url| accounts.access(ws, name, url, &id, &BTreeMap::new());
        assert!(access(None, "s", URL).is_err());
        assert!(access(Some("w"), "s", "https://other.example").is_err());
        assert!(accounts
            .commit(&dir, "copy", Some(&body), false, || Ok(()))
            .is_err());
        let client = access(Some("w"), "s", URL).unwrap();
        assert_eq!(
            accounts.summary(Some("w"), &body),
            Some(McpAccountState::SignedIn)
        );
        client.refused(Some(vec!["write".into()]));
        assert_eq!(
            accounts.summary(Some("w"), &body),
            Some(McpAccountState::MoreAccess)
        );
        let reopened = Accounts::new(Some(home.path().into()));
        assert!(
            matches!(reopened.status(Some("w"), URL, &id), McpLoginResult::Account { extra, .. } if extra == ["write"])
        );
        let renamed = dir.join("new.json");
        fs::rename(server, &renamed).unwrap();
        assert!(access(Some("w"), "new", URL).is_ok());
        accounts
            .commit(&dir, "new", None, false, || fs::remove_file(renamed))
            .unwrap();
        assert!(client.closed().is_cancelled());
        client.refused(None);
        assert!(!file.exists());
        assert!(access(Some("w"), "new", URL).is_err());
    }
}

#[cfg(test)]
mod recovery_tests;
