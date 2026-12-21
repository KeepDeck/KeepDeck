//! The owner of the per-instance history directory state. Preparation runs
//! once on a blocking thread; state transitions happen under a short lock,
//! never around file I/O, joins or cleanup. A late success after shutdown is
//! closed in the same background thread without publication. The ready run
//! path is published once to the supplied owner callback outside the lock;
//! the held directory itself stays here.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use super::history_dir::{self, HistoryClose, HistoryDir};

/// The lifecycle of the instance history directory.
pub(crate) enum HistoryState {
    Preparing,
    Ready(HistoryDir),
    Unavailable,
    Closed,
}

struct Slot {
    state: HistoryState,
    started: bool,
}

/// Where the directory stands, as the page hears it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HistoryStatus {
    Preparing,
    Ready,
    Unavailable,
}

/// Called once with the published run path after Ready is entered; never
/// called for Unavailable or after shutdown.
type ReadySink = Arc<dyn Fn(PathBuf) + Send + Sync>;

/// Shared owner stored in [`super::TerminalCore`].
#[derive(Clone)]
pub(crate) struct HistoryOwner {
    slot: Arc<Mutex<Slot>>,
    ready: ReadySink,
}

impl HistoryOwner {
    pub(crate) fn new(ready: impl Fn(PathBuf) + Send + Sync + 'static) -> Self {
        Self {
            slot: Arc::new(Mutex::new(Slot {
                state: HistoryState::Unavailable,
                started: false,
            })),
            ready: Arc::new(ready),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Slot> {
        self.slot
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Starts preparation once with `root`. No root, an already-started
    /// preparation, or a closed owner never starts another attempt.
    pub(crate) fn start(&self, root: Option<PathBuf>) {
        let Some(root) = root else {
            let mut unavailable = false;
            {
                let mut slot = self.lock();
                if slot.started || matches!(&slot.state, HistoryState::Closed) {
                    return;
                }
                slot.started = true;
                slot.state = HistoryState::Unavailable;
                unavailable = true;
            }
            if unavailable {
                log::warn!("terminal history root unavailable");
            }
            return;
        };
        {
            let mut slot = self.lock();
            if slot.started || matches!(&slot.state, HistoryState::Closed) {
                return;
            }
            slot.started = true;
            slot.state = HistoryState::Preparing;
        }
        let owner = self.clone();
        let _ = tauri::async_runtime::spawn_blocking(move || {
            let prepared = match ensure_parent_dirs(&root) {
                Ok(()) => HistoryDir::create(&root),
                Err(error) => Err(history_dir::Error::Io(error)),
            };
            owner.finish_prepare(prepared);
        });
    }

    fn finish_prepare(&self, result: Result<HistoryDir, history_dir::Error>) {
        let mut late = None;
        let mut published = None;
        let mut failure = None;
        {
            let mut slot = self.lock();
            match result {
                Ok(dir) => {
                    if matches!(&slot.state, HistoryState::Preparing) {
                        published = Some(dir.path().to_path_buf());
                        slot.state = HistoryState::Ready(dir);
                    } else {
                        late = Some(dir);
                    }
                }
                Err(error) => {
                    if matches!(&slot.state, HistoryState::Preparing) {
                        slot.state = HistoryState::Unavailable;
                    }
                    failure = Some(error);
                }
            }
        }
        if let Some(dir) = late {
            close_history(dir);
        }
        if let Some(error) = failure {
            log::warn!("terminal history unavailable: {error:?}");
        }
        if let Some(path) = published {
            let ready: &(dyn Fn(PathBuf) + Send + Sync) = self.ready.as_ref();
            ready(path);
        }
    }

    /// Where the directory stands, for the page: not started yet counts as
    /// being prepared, as the app's setup starts it; closed, as unavailable.
    pub(crate) fn status(&self) -> HistoryStatus {
        let slot = self.lock();
        match &slot.state {
            HistoryState::Ready(_) => HistoryStatus::Ready,
            HistoryState::Preparing => HistoryStatus::Preparing,
            HistoryState::Unavailable if !slot.started => HistoryStatus::Preparing,
            HistoryState::Unavailable | HistoryState::Closed => HistoryStatus::Unavailable,
        }
    }

    /// The ready run directory's path, cloned for handing to terminals; the
    /// directory owner remains here. None before Ready or after shutdown.
    pub(crate) fn ready_path(&self) -> Option<PathBuf> {
        let slot = self.lock();
        match &slot.state {
            HistoryState::Ready(dir) => Some(dir.path().to_path_buf()),
            _ => None,
        }
    }

    /// Moves to Closed once and returns a ready directory for the caller to
    /// close after its own work finishes. A preparation still in flight is
    /// not waited for; its late success closes in its own background thread.
    pub(crate) fn shutdown(&self) -> Option<HistoryDir> {
        let mut slot = self.lock();
        match std::mem::replace(&mut slot.state, HistoryState::Closed) {
            HistoryState::Ready(dir) => Some(dir),
            _ => None,
        }
    }
}

/// The root for the app setup: macOS uses the app cache directory with a
/// separate private profile folder; other platforms keep a separate root in
/// the system temp directory. Unit tests and the host harness use an
/// isolated temporary root rather than the real app cache.
pub(crate) fn app_root<R: tauri::Runtime>(app: &tauri::AppHandle<R>) -> Option<PathBuf> {
    #[cfg(all(target_os = "macos", not(any(test, feature = "host-harness"))))]
    {
        use tauri::Manager as _;
        let cache = app.path().app_cache_dir().ok()?;
        Some(cache.join(profile_folder()))
    }
    #[cfg(any(not(target_os = "macos"), test, feature = "host-harness"))]
    {
        let _ = app;
        Some(isolated_root())
    }
}

#[cfg(all(target_os = "macos", not(any(test, feature = "host-harness"))))]
fn profile_folder() -> String {
    let profile = if cfg!(debug_assertions) {
        "dev"
    } else {
        "release"
    };
    format!("terminal-history-{profile}")
}

#[cfg(any(not(target_os = "macos"), test, feature = "host-harness"))]
fn isolated_root() -> PathBuf {
    #[cfg(any(test, feature = "host-harness"))]
    {
        let profile = if cfg!(debug_assertions) {
            "dev"
        } else {
            "release"
        };
        std::env::temp_dir().join(format!(
            "keepdeck-history-test-{}-{}",
            profile,
            std::process::id()
        ))
    }
    #[cfg(not(any(test, feature = "host-harness")))]
    {
        history_dir::default_root()
    }
}

/// Ensure the parent directory of `root` exists before the strict root
/// creation. Missing components are made owner-only; existing components
/// keep their permissions and must be directories (never followed links).
/// Concurrent creators may race on the same component and simply accept the
/// other creator's directory.
fn ensure_parent_dirs(root: &Path) -> io::Result<()> {
    let Some(parent) = root.parent() else {
        return Ok(());
    };
    if parent.as_os_str().is_empty() {
        return Ok(());
    }
    let mut missing = Vec::new();
    let mut at = parent;
    loop {
        match fs::symlink_metadata(at) {
            Ok(meta) => {
                if !meta.file_type().is_dir() {
                    return Err(io::Error::new(
                        io::ErrorKind::AlreadyExists,
                        "history parent is not a directory",
                    ));
                }
                break;
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                missing.push(at.to_path_buf());
                match at.parent() {
                    Some(up) if !up.as_os_str().is_empty() => at = up,
                    _ => break,
                }
            }
            Err(error) => return Err(error),
        }
    }
    for dir in missing.into_iter().rev() {
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        match builder.create(&dir) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                let meta = fs::symlink_metadata(&dir)?;
                if !meta.file_type().is_dir() {
                    return Err(io::Error::new(
                        io::ErrorKind::AlreadyExists,
                        "history parent is not a directory",
                    ));
                }
            }
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

/// Closes a directory outside any state lock and records its outcome without
/// logging terminal content.
pub(crate) fn close_history(dir: HistoryDir) {
    match dir.close() {
        Ok(HistoryClose::Closed) => {}
        Ok(HistoryClose::Retained) => {
            log::warn!("terminal history: run retained for the next startup");
        }
        Err(error) => log::warn!("terminal history: close failed: {error:?}"),
    }
}
