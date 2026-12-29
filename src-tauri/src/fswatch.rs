//! Shared filesystem-directory watching — the one watcher primitive and the
//! one keyed registry, used by BOTH the worktree HEAD watcher (`head_watch`)
//! and the project-file watcher (`project_fs`). Rather than each feature
//! hand-rolling a `notify` watcher and a `Mutex<HashMap<_, Watcher>>`, they
//! share this.
//!
//! The `watch_dir*` primitives are passive: the OS notifies us (FSEvents on
//! macOS, inotify on Linux), and we hold NO handle on the watched files —
//! a watched directory (a gitdir, a project folder open in the tree) is
//! never blocked or slowed. The REGISTRY below is broader than the passive
//! family: it also hosts the session-tail pollers (`session_tail`), which
//! actively stat one file per tick because OS events are blind to appends
//! on a still-open file — see that module's doc for the reproduced why.

use std::collections::HashMap;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher};

/// Watch `dir` NON-RECURSIVELY, invoking `on_event` for every filesystem event
/// the OS reports on it; the caller filters by `event.kind`/`event.paths`
/// inside the closure. Non-recursive on purpose: a watcher over one
/// directory-of-interest must never descend into a large subtree it doesn't
/// care about (a `node_modules`, a whole worktree). Returns the live watcher —
/// hold it to keep watching, drop it to stop.
pub fn watch_dir(
    dir: &Path,
    on_event: impl Fn(&Event) + Send + 'static,
) -> Result<RecommendedWatcher, String> {
    watch(dir, RecursiveMode::NonRecursive, move |result| {
        if let Ok(event) = result {
            on_event(&event);
        }
    })
}

/// Subscribers that must recover lost observations receive the entire result,
/// including backend errors and rescan flags. No throttling here.
pub(crate) fn watch(
    dir: &Path,
    mode: RecursiveMode,
    on_event: impl FnMut(notify::Result<Event>) + Send + 'static,
) -> Result<RecommendedWatcher, String> {
    let mut watcher = notify::recommended_watcher(on_event).map_err(|e| e.to_string())?;
    watcher.watch(dir, mode).map_err(|e| e.to_string())?;
    Ok(watcher)
}

/// A registry of live watchers keyed by a caller-chosen string. Inserting
/// under a key that already exists REPLACES (and thereby stops) the prior
/// watcher; removing stops it (the watcher drops). Thread-safe and
/// `Default` — designed to sit behind Tauri managed state, wrapped in a
/// newtype so distinct call sites (`HeadWatchers`, `ProjectFsWatchers`,
/// `UsageTails`) get distinct managed types. Generic over the watcher kind
/// so the polling family shares it too.
pub struct WatchRegistry<W = RecommendedWatcher> {
    inner: Mutex<HashMap<String, W>>,
}

// Manual, not derived: a derive would demand `W: Default`, and watchers
// have no Default — an empty registry needs none.
impl<W> Default for WatchRegistry<W> {
    fn default() -> Self {
        Self {
            inner: Mutex::new(HashMap::new()),
        }
    }
}

impl<W> WatchRegistry<W> {
    /// Register (or replace) the watcher under `key`.
    pub fn insert(&self, key: String, watcher: W) {
        self.lock().insert(key, watcher);
    }

    /// Stop and forget the watcher under `key`; an unknown key is a no-op.
    pub fn remove(&self, key: &str) {
        self.lock().remove(key);
    }

    /// Run `f` on the watcher under `key`, if there is one.
    pub fn with<T>(&self, key: &str, f: impl FnOnce(&W) -> T) -> Option<T> {
        self.lock().get(key).map(f)
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<String, W>> {
        self.inner.lock().expect("watch registry poisoned")
    }
}

pub(crate) type ProjectWatches<W = RecommendedWatcher> = WatchRegistry<ProjectWatch<W>>;

/// The webview shares one subscription per original path string. Retain the
/// directory it actually observes, never the first subscriber's permissions.
pub(crate) struct ProjectWatch<W> {
    directory: PathBuf,
    identity: (u64, u64),
    _watcher: W,
}

/// A refusal must not disclose a path or whether another caller watches it.
pub(crate) fn unavailable() -> String {
    "watch_unavailable".into()
}

fn directory_id(canonical: &Path) -> Result<(u64, u64), String> {
    let metadata = canonical.symlink_metadata().map_err(|_| unavailable())?;
    if !metadata.is_dir() {
        return Err(unavailable());
    }
    Ok((metadata.dev(), metadata.ino()))
}

impl<W> ProjectWatch<W> {
    pub(crate) fn start(
        directory: PathBuf,
        spawn: impl FnOnce(&Path) -> Result<W, String>,
    ) -> Result<Self, String> {
        let identity = directory_id(&directory)?;
        let watcher = spawn(&directory)?;
        // A replacement while arming must not inherit the new subscription.
        if directory_id(&directory)? != identity {
            return Err(unavailable());
        }
        Ok(Self {
            directory,
            identity,
            _watcher: watcher,
        })
    }
}

impl<W> WatchRegistry<ProjectWatch<W>> {
    /// Admission only. A refusal must leave the existing subscribers alone.
    pub(crate) fn join(
        &self,
        path: &str,
        roots: &[String],
        everywhere: bool,
    ) -> Result<(), String> {
        let directory = crate::containment::resolve_within(path, roots, everywhere)
            .map_err(|_| unavailable())?;
        let identity = directory_id(&directory)?;
        let matches = self.with(path, |active| {
            active.directory == directory && active.identity == identity
        });
        if matches == Some(true) {
            Ok(())
        } else {
            Err(unavailable())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::mpsc;
    use std::time::Duration;

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    fn temp_dir() -> PathBuf {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir()
            .join(format!("keepdeck-fswatch-{}-{n}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn watch_dir_delivers_a_child_change() {
        let dir = temp_dir();
        let (tx, rx) = mpsc::channel::<()>();
        let _watcher = watch_dir(&dir, move |_event| {
            let _ = tx.send(());
        })
        .expect("watch");

        fs::write(dir.join("new.txt"), "hi").unwrap();

        rx.recv_timeout(Duration::from_secs(10))
            .expect("an fs event within 10s");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn watch_dir_recursive_sees_a_nested_change() {
        let dir = temp_dir();
        let nested = dir.join("a/b/c");
        fs::create_dir_all(&nested).unwrap();

        let (tx, rx) = mpsc::channel::<PathBuf>();
        let _watcher = watch(&dir, RecursiveMode::Recursive, move |result| {
            let Ok(event) = result else { return };
            for p in &event.paths {
                let _ = tx.send(p.clone());
            }
        })
        .expect("watch");

        fs::write(nested.join("deep.txt"), "hi").unwrap();

        // The non-recursive sibling would never report a grandchild.
        let mut seen = rx
            .recv_timeout(Duration::from_secs(10))
            .expect("an fs event within 10s");
        while !seen.ends_with("deep.txt") {
            seen = rx
                .recv_timeout(Duration::from_secs(5))
                .expect("the nested file's event");
        }
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn project_watch_join_checks_each_callers_scope_and_the_original_directory() {
        use crate::test_app;
        use serde_json::{json, Value};
        use std::os::unix::fs::symlink;

        test_app::meet(
            |home| crate::tests::mock_app(home, test_app::screens),
            |_, window| {
                let call = |cmd: &str, body: Value| {
                    let request = tauri::webview::InvokeRequest {
                        cmd: cmd.into(),
                        callback: tauri::ipc::CallbackFn(0),
                        error: tauri::ipc::CallbackFn(1),
                        url: "tauri://localhost".parse().unwrap(),
                        body: tauri::ipc::InvokeBody::Json(body),
                        headers: Default::default(),
                        invoke_key: tauri::test::INVOKE_KEY.to_string(),
                    };
                    tauri::test::get_ipc_response(window, request).map(|_| ())
                };
                for service in ["fs", "git"] {
                    let tmp = tempfile::tempdir().unwrap();
                    let root = tmp.path();
                    let dir = root.join("original");
                    let link = root.join("private-link");
                    let moved = root.join("moved");
                    fs::create_dir(&dir).unwrap();
                    symlink(&dir, &link).unwrap();
                    assert!(std::process::Command::new("git")
                        .current_dir(&dir)
                        .env_clear()
                        .env("PATH", std::env::var_os("PATH").unwrap())
                        .env("HOME", root)
                        .env("GIT_CONFIG_NOSYSTEM", "1")
                        .env("GIT_TEMPLATE_DIR", "")
                        .args(["init", "-q", "-b", "main"])
                        .status()
                        .unwrap()
                        .success());

                    let watch = format!("project_{service}_watch");
                    let join = |path: &Path, roots: &[&Path]| {
                        call(
                            &watch,
                            json!({
                                "path": path, "roots": roots, "everywhere": false, "join": true
                            }),
                        )
                    };
                    let denied = Err(json!("watch_unavailable"));
                    let first = call(
                        &watch,
                        json!({"path": link, "roots": [], "everywhere": false, "join": false}),
                    );
                    assert_eq!(first, denied);
                    assert_eq!(join(&link, &[root]), denied);
                    // Legacy callers omit join. A new subscriber needs its own grant.
                    call(
                        &watch,
                        json!({"path": link, "roots": [], "everywhere": true}),
                    )
                    .unwrap();
                    assert_eq!(join(&link, &[]), denied);
                    assert_eq!(join(&dir, &[root]), denied);
                    join(&link, &[root]).unwrap();

                    // Same inode under a different name, then a different inode at
                    // the original name. Both are still inside the caller's roots.
                    fs::rename(&dir, &moved).unwrap();
                    fs::remove_file(&link).unwrap();
                    symlink(&moved, &link).unwrap();
                    assert_eq!(join(&link, &[root]), denied);
                    fs::create_dir(&dir).unwrap();
                    fs::remove_file(&link).unwrap();
                    symlink(&dir, &link).unwrap();
                    assert_eq!(join(&link, &[root]), denied);
                    fs::remove_dir(&dir).unwrap();
                    fs::rename(&moved, &dir).unwrap();
                    join(&link, &[root]).unwrap();
                    call(&format!("project_{service}_unwatch"), json!({"path": link})).unwrap();
                    assert_eq!(join(&link, &[root]), denied);
                }
            },
        );
    }

    #[test]
    fn registry_insert_then_remove_is_idempotent() {
        let dir = temp_dir();
        let registry = WatchRegistry::default();
        registry.insert("k".to_string(), watch_dir(&dir, |_| {}).unwrap());
        registry.remove("k");
        registry.remove("k"); // unknown key now — no panic
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn registry_reaches_the_watcher_under_a_key_and_only_that_one() {
        let registry: WatchRegistry<u32> = WatchRegistry::default();
        registry.insert("k".to_string(), 7);
        assert_eq!(registry.with("k", |watcher| watcher + 1), Some(8));
        assert_eq!(registry.with("other", |watcher| watcher + 1), None);
    }
}
