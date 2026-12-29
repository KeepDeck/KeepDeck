//! Only unambiguous settings owned by this common config can be edited.
//! Raw settings and Git diagnostics stay inside the adapter.
use super::{branch, Error, Error::*, Remote};
use crate::{checkout::Checkout, cmd, guard};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::atomic::AtomicBool;

const LIMIT: usize = 512 * 1024;

fn component(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 255
        && !matches!(value, "." | "..")
        && value
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b'_'))
}

pub(super) fn valid_name(name: &str) -> bool {
    name.len() <= 255
        && !name.starts_with('-')
        && !name.contains("..")
        && name.split('/').all(|part| {
            component(part)
                && !part.starts_with('.')
                && !part.ends_with('.')
                && !part.ends_with(".lock")
        })
}

// No local paths, helpers, HTTP userinfo, escapes, query strings or
// fragments. Only the conventional SSH account can appear in the authority.
pub(super) fn valid_url(url: &str) -> bool {
    if url.len() > 2048 {
        return false;
    }
    let (host, path) = if let Some(scp) = url.strip_prefix("git@") {
        let Some(pair) = scp.split_once(':') else {
            return false;
        };
        pair
    } else {
        let Some(rest) = url
            .strip_prefix("https://")
            .or_else(|| url.strip_prefix("ssh://git@"))
            .or_else(|| url.strip_prefix("ssh://"))
        else {
            return false;
        };
        let Some((authority, path)) = rest.split_once('/') else {
            return false;
        };
        let host = match authority.split_once(':') {
            Some((host, port))
                if port.bytes().all(|b| b.is_ascii_digit())
                    && port.parse::<u16>().is_ok_and(|n| n > 0) =>
            {
                host
            }
            Some(_) => return false,
            None => authority,
        };
        (host, path)
    };
    host.len() <= 253
        && host.split('.').all(|label| {
            !label.is_empty()
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'-')
        })
        && path
            .strip_suffix('/')
            .unwrap_or(path)
            .split('/')
            .all(component)
}

pub(super) fn fetch(name: &str) -> String {
    format!("+refs/heads/*:refs/remotes/{name}/*")
}

#[derive(Default)]
pub(super) struct Tracking {
    pub remote: Option<String>,
    pub push: Option<String>,
    pub merge: Option<String>,
}

#[derive(Default)]
pub(super) struct Settings {
    pub remotes: BTreeMap<String, Remote>,
    pub tracking: BTreeMap<String, Tracking>,
    pub default: Option<String>,
    pub fetched: BTreeSet<String>,
}

fn set(slot: &mut Option<String>, value: &str) -> Result<(), Error> {
    if slot.replace(value.to_owned()).is_some() {
        return Err(Unsupported);
    }
    Ok(())
}

pub(super) fn names(root: &Path, cancelled: Option<&AtomicBool>) -> Result<BTreeSet<String>, Error> {
    let output = guard::read_with_cancel(root, &["remote"], LIMIT, cancelled)?;
    if output.truncated {
        return Err(Unsupported);
    }
    let text = std::str::from_utf8(&output.bytes).map_err(|_| Unsupported)?;
    text.lines()
        .map(|name| valid_name(name).then(|| name.to_owned()).ok_or(Unsupported))
        .collect()
}

impl Settings {
    fn insert(&mut self, key: &str, value: &str) -> Result<(), Error> {
        if key == "remote.pushdefault" {
            return set(&mut self.default, value);
        }
        let (group, key) = key.split_once('.').ok_or(Unsupported)?;
        let (name, field) = key.rsplit_once('.').ok_or(Unsupported)?;
        match group {
            "remote" if valid_name(name) => {
                let info = self
                    .remotes
                    .entry(name.to_owned())
                    .or_insert_with(|| Remote {
                        name: name.to_owned(),
                        url: None,
                        push: None,
                    });
                match field {
                    "url" if valid_url(value) => set(&mut info.url, value),
                    "pushurl" if valid_url(value) => set(&mut info.push, value),
                    "fetch" if value == fetch(name) && self.fetched.insert(name.to_owned()) => {
                        Ok(())
                    }
                    _ => Err(Unsupported),
                }
            }
            "branch" if !name.is_empty() && !name.chars().any(char::is_control) => {
                let branch = self.tracking.entry(name.to_owned()).or_default();
                match field {
                    "remote" => set(&mut branch.remote, value),
                    "pushremote" => set(&mut branch.push, value),
                    "merge" if value.starts_with("refs/heads/") => set(&mut branch.merge, value),
                    _ => Err(Unsupported),
                }
            }
            _ => Err(Unsupported),
        }
    }

    pub fn read(checkout: &Checkout) -> Result<Self, Error> {
        Self::read_with_cancel(checkout, &AtomicBool::new(false))
    }

    pub(super) fn read_with_cancel(checkout: &Checkout, cancelled: &AtomicBool) -> Result<Self, Error> {
        let root = checkout.selected();
        let mut settings = Self::default();
        // Conditional includes can resolve differently in another worktree
        // or after a rename. Rewrites can redirect even a newly added URL.
        let (cmd, shown) = guard::command(
            root,
            &[
                "config",
                "--includes",
                "-z",
                "--show-origin",
                "--show-scope",
                "--get-regexp",
                r"^(remote\.|remotes\.|branch\..*\.(remote|merge|pushremote)$|url\.|include(if)?\.|extensions\.worktreeconfig$)",
            ],
        );
        if let Some(keys) = cmd::lookup(cmd, shown, LIMIT, cancelled, "")? {
            if keys.truncated {
                return Err(Unsupported);
            }
            let raw = keys.bytes.strip_suffix(&[0]).ok_or(Unsupported)?;
            let mut fields = std::str::from_utf8(raw)
                .map_err(|_| Unsupported)?
                .split('\0');
            let file = checkout.layout().common.join("config");
            while let Some(scope) = fields.next() {
                let origin = fields
                    .next()
                    .and_then(|v| v.strip_prefix("file:"))
                    .ok_or(Unsupported)?;
                if scope != "local" || root.join(origin) != file {
                    return Err(Unsupported);
                }
                let (key, value) = fields
                    .next()
                    .and_then(|row| row.split_once('\n'))
                    .ok_or(Unsupported)?;
                settings.insert(key, value)?;
            }
        }
        if settings.remotes.values().any(|r| r.url.is_none())
            || !settings.remotes.keys().eq(names(root, Some(cancelled))?.iter())
        {
            return Err(Unsupported);
        }
        Ok(settings)
    }

    // A remote name may itself contain slashes. Never let two fetch
    // refspecs claim the same namespace, including case aliases.
    pub fn check_namespace(&self, name: &str) -> Result<(), Error> {
        if self
            .remotes
            .keys()
            .any(|other| other != name && branch::conflicts(other.as_bytes(), name.as_bytes()))
        {
            return Err(Unsupported);
        }
        Ok(())
    }

    pub fn affected(&self, name: &str) -> Vec<String> {
        self.tracking
            .iter()
            .filter(|(_, row)| {
                row.remote.as_deref() == Some(name) || row.push.as_deref() == Some(name)
            })
            .map(|(branch, _)| branch.clone())
            .collect()
    }
}

// Require one effective fetch URL and exactly the expected push destination.
pub(super) fn effective(root: &Path, info: &Remote) -> Result<(), Error> {
    effective_with_cancel(root, info, None)
}

pub(super) fn effective_with_cancel(
    root: &Path,
    info: &Remote,
    cancelled: Option<&AtomicBool>,
) -> Result<(), Error> {
    let url = info.url.as_deref().ok_or(Unsupported)?;
    for (push, expected) in [(false, url), (true, info.push.as_deref().unwrap_or(url))] {
        let mut args = vec!["remote", "get-url", "--all"];
        if push {
            args.push("--push");
        }
        args.extend(["--", &info.name]);
        let out = guard::read_with_cancel(root, &args, 2049, cancelled)?;
        if out.truncated || out.bytes.strip_suffix(b"\n") != Some(expected.as_bytes()) {
            return Err(Unsupported);
        }
    }
    Ok(())
}
