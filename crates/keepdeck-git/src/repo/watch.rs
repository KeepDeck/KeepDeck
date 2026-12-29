//! Share only the work of checking a burst of filesystem notifications.
//! Subscriptions retain separate lifetimes and callbacks. No decision about
//! a path survives the batch, including decisions based on global excludes.
use crate::{cmd, guard, layout, status, GitError};
use std::collections::BTreeSet;
use std::fs::File;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex, Weak};
use std::time::{Duration, Instant};

const WINDOW: Duration = Duration::from_millis(100);
const MAX_PATHS: usize = 256;
const MAX_TREES: usize = 16;
const MAX_WORKERS: usize = 16;

type Signal = dyn Fn(bool) + Send + Sync;

struct Change {
    relative: String,
    signal: Weak<Signal>,
    epoch: u64,
}

struct Worker {
    dirs: Arc<Directories>,
    tx: mpsc::SyncSender<Change>,
    cancelled: Arc<AtomicBool>,
    epoch: Arc<AtomicU64>,
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Release);
    }
}

// Pin all three identities, including the private index directory of a
// linked worktree. A replacement at the same path gets a separate queue.
struct Directories {
    paths: [PathBuf; 3],
    held: [File; 3],
}

impl Directories {
    fn matches(&self, paths: [&Path; 3]) -> bool {
        self.paths
            .iter()
            .zip(&self.held)
            .zip(paths)
            .all(|((path, file), at)| {
                path == at
                    && file.metadata().is_ok_and(|held| {
                        at.symlink_metadata().is_ok_and(|now| {
                            now.is_dir() && now.dev() == held.dev() && now.ino() == held.ino()
                        })
                    })
            })
    }

    fn quiet(&self, batch: &Batch, cancel: &AtomicBool) -> Result<bool, GitError> {
        let [tree, private, common] = &self.paths;
        let current = || self.matches([tree, private, common]);
        if !current() {
            return Ok(false);
        }
        let routing = layout::discover_with_cancel(tree, Some(cancel))?;
        if routing.root != *tree || routing.private != *private || routing.common != *common {
            return Ok(false);
        }
        let index = || status::index_stamp(&self.held[1]).ok();
        let Some(before) = index() else {
            return Ok(false);
        };
        let read = |args: &[&str], cap| {
            let (git, shown) = guard::command(tree, args);
            cmd::run_interruptible(
                git,
                Stdio::null(),
                shown,
                Some(cap),
                Some(cmd::GIT_TIMEOUT),
                Some(cancel),
            )
        };
        // check-ignore does not accept literal pathspec magic. The collector
        // admits only simple ASCII top-level directory names.
        let mut args = vec!["check-ignore", "--no-index", "--"];
        args.extend(batch.tops.iter().map(String::as_str));
        let ignored = read(&args, 8192)?;
        if ignored.truncated || ignored.bytes != format!("{}\n", args[3..].join("\n")).as_bytes() {
            return Ok(false);
        }
        // A custom excludes file can itself be inside the ignored tree.
        // Even a path elsewhere can alias it. Don't resolve arbitrary
        // configured paths or cache this decision across batches.
        let excludes = read(
            &["config", "--null", "--default", "", "--get", "core.excludesFile"],
            1,
        )?;
        if excludes.truncated || excludes.bytes != b"\0" {
            return Ok(false);
        }
        // Directory rules do not exclude forced index entries. Include
        // case aliases and gitlinks and compare complete path components.
        let specs: Vec<_> = batch
            .tops
            .iter()
            .map(|name| format!(":(icase,literal){name}"))
            .collect();
        let mut args = vec!["ls-files", "--cached", "-z", "--"];
        args.extend(specs.iter().map(String::as_str));
        let tracked = read(&args, 512 * 1024)?;
        Ok(!tracked.truncated
            && batch.disjoint(&tracked.bytes)
            && index() == Some(before)
            && current())
    }
}

#[derive(Default)]
struct Batch {
    paths: BTreeSet<String>,
    tops: BTreeSet<String>,
    listeners: Vec<Weak<Signal>>,
}

impl Batch {
    fn add(&mut self, event: Change) {
        if !self.listeners.iter().any(|s| s.ptr_eq(&event.signal)) {
            self.listeners.push(event.signal);
        }
        let (top, _) = event.relative.split_once('/').expect("queued subtree path");
        self.tops.insert(top.to_owned());
        self.paths.insert(event.relative.to_ascii_lowercase());
    }

    fn disjoint(&self, output: &[u8]) -> bool {
        if output.is_empty() {
            return true;
        }
        let Some(bytes) = output.strip_suffix(&[0]) else {
            return false;
        };
        for path in bytes.split(|b| *b == 0) {
            if path.is_empty() || !path.is_ascii() || path.len() > 1024 {
                return false;
            }
            let name = String::from_utf8_lossy(path).to_ascii_lowercase();
            // A directory rename/delete can cover a tracked file, and a
            // tracked submodule can be an ancestor of the reported path.
            if name
                .match_indices('/')
                .any(|(i, _)| self.paths.contains(&name[..i]))
                || self.paths.contains(&name)
            {
                return false;
            }
            let prefix = format!("{name}/");
            if self
                .paths
                .range(prefix.clone()..)
                .next()
                .is_some_and(|p| p.starts_with(&prefix))
            {
                return false;
            }
        }
        true
    }
}

fn collect(
    rx: mpsc::Receiver<Change>,
    dirs: Arc<Directories>,
    epoch: Arc<AtomicU64>,
    cancel: Arc<AtomicBool>,
) {
    while let Ok(first) = rx.recv() {
        let end = Instant::now() + WINDOW;
        let version = first.epoch;
        let mut batch = Batch::default();
        batch.add(first);
        let mut overflow = false;
        while let Some(left) = end.checked_duration_since(Instant::now()) {
            match rx.recv_timeout(left) {
                Ok(event) => {
                    overflow |= event.epoch != version;
                    batch.add(event);
                    if batch.paths.len() >= MAX_PATHS
                        || batch.tops.len() > MAX_TREES
                        || batch.listeners.len() >= MAX_PATHS
                    {
                        overflow = true;
                        break;
                    }
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
                Err(mpsc::RecvTimeoutError::Timeout) => break,
            }
        }
        if cancel.load(Ordering::Acquire) {
            return;
        }
        batch.listeners.retain(|s| s.strong_count() > 0);
        if batch.listeners.is_empty() {
            continue;
        }
        let current = || epoch.load(Ordering::Acquire) == version;
        // An isolated edit doesn't justify probing Git. Metadata and rule
        // changes arriving mid-probe also take the ordinary notification path.
        if !overflow
            && batch.paths.len() > 1
            && current()
            && dirs.quiet(&batch, &cancel).unwrap_or(false)
            && current()
        {
            continue;
        }
        for signal in batch.listeners.into_iter().filter_map(|s| s.upgrade()) {
            signal(false);
        }
    }
}

/// Keep this handle only for the lifetime of the native subscription.
#[derive(Clone)]
pub struct Filter(Arc<Worker>);

impl Filter {
    pub fn open(tree: &Path, private: &Path, common: &Path) -> Option<Self> {
        static LIVE: Mutex<Vec<Weak<Worker>>> = Mutex::new(Vec::new());
        // A selection below the checkout has no .git entry. Its events
        // must go straight to the subscriber, without a batch or a probe.
        tree.join(".git").symlink_metadata().ok()?;
        let mut active = LIVE.lock().ok()?;
        active.retain(|w| w.strong_count() > 0);
        if let Some(worker) = active
            .iter()
            .filter_map(Weak::upgrade)
            .find(|w| w.dirs.matches([tree, private, common]))
        {
            return Some(Self(worker));
        }
        if active.len() >= MAX_WORKERS {
            return None;
        }
        let dirs = Arc::new(Directories {
            paths: [tree, private, common].map(Path::to_owned),
            held: [
                File::open(tree).ok()?,
                File::open(private).ok()?,
                File::open(common).ok()?,
            ],
        });
        let (tx, rx) = mpsc::sync_channel(MAX_PATHS * 2);
        let cancelled = Arc::new(AtomicBool::new(false));
        let epoch = Arc::new(AtomicU64::default());
        let worker = Arc::new(Worker {
            dirs: dirs.clone(),
            tx,
            cancelled: cancelled.clone(),
            epoch: epoch.clone(),
        });
        std::thread::Builder::new()
            .name("git-watch".into())
            .spawn(move || collect(rx, dirs, epoch, cancelled))
            .ok()?;
        active.push(Arc::downgrade(&worker));
        Some(Self(worker))
    }

    pub fn invalidate(&self) {
        self.0.epoch.fetch_add(1, Ordering::Release);
    }

    /// False means the caller must deliver the event immediately. The OS
    /// callback only checks the path and tries a bounded, nonblocking send.
    pub fn defer(&self, path: &Path, signal: &Arc<Signal>) -> bool {
        let Some(rel) = path
            .strip_prefix(&self.0.dirs.paths[0])
            .ok()
            .and_then(Path::to_str)
        else {
            return false;
        };
        let Some((top, _)) = rel.split_once('/') else {
            return false;
        };
        if rel.len() > 1024
            || !rel.is_ascii()
            || top.len() > 255
            || !top
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b'_'))
            || rel.split('/').any(|s| {
                matches!(s, "" | "." | "..")
                    || s.eq_ignore_ascii_case(".gitignore")
                    || s.eq_ignore_ascii_case(".git")
            })
        {
            return false;
        }
        self.0
            .tx
            .try_send(Change {
                relative: rel.to_owned(),
                signal: Arc::downgrade(signal),
                epoch: self.0.epoch.load(Ordering::Acquire),
            })
            .is_ok()
    }
}
