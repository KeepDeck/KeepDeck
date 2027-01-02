//! Single worker at a time, with admission before entering the blocking pool.
//! Hold no lifecycle borrow while waiting for the worker or reading files.
use crate::domain::project_access::{self, ProjectAccess, ProjectAccessEntry};
use crate::domain::{
    self, Binding, Effect, Event, PreviewFailure as Error, PreviewKind, PreviewMode, PreviewOpen,
    PreviewRender, State, IMAGE_LIMIT, TEXT_LIMIT,
};
use keepdeck_fs::beneath::{open_beneath, open_dir, stat_beneath, stat_of, Kind, Stat};
use keepdeck_lifecycle_api::{LiveRoots, PluginRoots};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use uuid::Uuid;

mod css;
mod html;
#[cfg(target_os = "macos")]
mod pdf;
mod raster;
mod resources;
pub use resources::local_target;

type Result<T> = std::result::Result<T, Error>;

pub struct Previews {
    roots: Box<dyn Fn() -> LiveRoots + Send + Sync>,
    requests: Mutex<BTreeMap<String, Arc<AtomicBool>>>,
    worker: Mutex<()>,
    launch: Uuid,
    unbounded: fn(&Path) -> bool,
}

/// Resolve outside the lifecycle borrow. A root must survive both the
/// filesystem lookup and the original operation, even on a late check.
pub fn project_access(
    page: &[ProjectAccessEntry],
    original: Option<&ProjectAccess>,
    current: impl Fn() -> PluginRoots,
    resolve: impl FnOnce(&[String]) -> Option<(String, Vec<String>)>,
) -> Result<ProjectAccess> {
    let check = project_access::Check::begin(page, &current());
    let (path, roots) = resolve(&check.roots()).ok_or(Error::Denied)?;
    let event = project_access::Resolved {
        path,
        roots,
        page,
        live: &current(),
    };
    let next = project_access::update(original, check, event);
    match next.effects.as_slice() {
        [] => next.state.ok_or(Error::Invalid),
        [error] => Err(*error),
        _ => Err(Error::Invalid),
    }
}

impl Previews {
    pub fn new(
        unbounded: fn(&Path) -> bool,
        roots: impl Fn() -> LiveRoots + Send + Sync + 'static,
    ) -> Self {
        Self {
            roots: Box::new(roots),
            unbounded,
            requests: Mutex::default(),
            worker: Mutex::new(()),
            launch: Uuid::new_v4(),
        }
    }

    pub fn begin(self: &Arc<Self>, id: String, path: String) -> Result<Request> {
        self.begin_for(id, path, None)
    }

    pub fn begin_for(
        self: &Arc<Self>,
        id: String,
        path: String,
        target: Option<&domain::PreviewTarget>,
    ) -> Result<Request> {
        if id.is_empty() || id.len() > 128 || path.len() > 4096 || !normal(&path) {
            return Err(Error::Invalid);
        }
        let state = advance(
            &State::New,
            Event::Start(&(self.roots)(), &path, target),
        )?;
        let mut requests = self.requests.lock().map_err(|_| Error::Unavailable)?;
        if requests.len() >= 4 || requests.contains_key(&id) {
            return Err(Error::Busy);
        }
        let cancelled = Arc::new(AtomicBool::new(false));
        requests.insert(id.clone(), cancelled.clone());
        Ok(Request {
            owner: self.clone(),
            id,
            cancelled,
            path,
            state,
        })
    }

    pub fn cancel(&self, id: &str) {
        if let Some(flag) = self
            .requests
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(id)
        {
            flag.store(true, Ordering::Release);
        }
    }
}

fn advance(state: &State, event: Event<'_>) -> Result<State> {
    let next = domain::update(state, event);
    match next.effects.as_slice() {
        [Effect::Read | Effect::Publish] => next.state.ok_or(Error::Invalid),
        [Effect::Reject(error)] => Err(*error),
        _ => Err(Error::Invalid),
    }
}

pub struct Request {
    owner: Arc<Previews>,
    id: String,
    cancelled: Arc<AtomicBool>,
    path: String,
    state: State,
}

impl Drop for Request {
    fn drop(&mut self) {
        self.owner
            .requests
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.id);
    }
}

impl Request {
    fn check(&self) -> Result<()> {
        if self.cancelled.load(Ordering::Acquire) {
            advance(&self.state, Event::Cancel)?;
        }
        Ok(())
    }

    pub fn open(self) -> Result<PreviewOpen> {
        self.read(|doc, bytes, version| {
            Ok(domain::opened(
                self.path.clone(),
                bytes,
                doc.stat.len,
                version,
            ))
        })
    }

    pub fn render(self, expected: &str, mode: PreviewMode) -> Result<PreviewRender> {
        self.read(|doc, bytes, version| {
            if version != expected {
                return Err(Error::Changed);
            }
            match (mode, domain::kind(&bytes)) {
                (PreviewMode::Image, Some(PreviewKind::Image)) => {
                    let bytes = doc.complete(bytes, IMAGE_LIMIT)?;
                    self.check()?;
                    let image = raster::decode(&bytes)?;
                    Ok(PreviewRender::Image {
                        src: image.src,
                        width: image.width,
                        height: image.height,
                    })
                }
                #[cfg(target_os = "macos")]
                (PreviewMode::Pdf { page, width }, Some(PreviewKind::Pdf)) => {
                    domain::pdf::validate(page, width)?;
                    let bytes = doc.complete(bytes, domain::pdf::LIMIT)?;
                    self.check()?;
                    pdf::render(bytes, page, width, &self)
                }
                (PreviewMode::Html, None) => {
                    let text = domain::page::document(&self.path, doc.stat.len, bytes)?;
                    Ok(PreviewRender::Html {
                        html: html::render(&self, doc, text)?,
                    })
                }
                _ => Err(Error::Unsupported),
            }
        })
    }

    fn read<T>(&self, build: impl FnOnce(&Document, Vec<u8>, String) -> Result<T>) -> Result<T> {
        let _worker = self.owner.worker.lock().map_err(|_| Error::Unavailable)?;
        self.check()?;
        let State::Reading(binding) = &self.state else {
            return Err(Error::Invalid);
        };
        let current = (self.owner.roots)();
        if domain::select(&current, &self.path).as_ref() != Ok(binding) {
            return Err(Error::Denied);
        }
        let doc = Document::open(binding, &self.path)?;
        let bytes = doc.prefix()?;
        let version = doc.version(self.owner.launch, binding, &bytes)?;
        self.check()?;
        let answer = build(&doc, bytes, version)?;
        let unchanged = doc.unchanged(binding, &self.path);
        self.check()?;
        advance(
            &self.state,
            Event::Finish(&(self.owner.roots)(), &self.path, unchanged),
        )?;
        Ok(answer)
    }
}

fn normal(path: &str) -> bool {
    path.starts_with('/')
        && !path.contains('\0')
        && path[1..].split('/').all(|c| !matches!(c, "" | "." | ".."))
}

// Walk even the ancestors of the granted directory without following a
// user-controlled symlink. Darwin's shared temporary paths are OS aliases.
fn root_dir(cwd: &str) -> Result<File> {
    let cwd = cwd.trim_end_matches('/');
    if !normal(cwd) {
        return Err(Error::Denied);
    }
    let name = domain::path_name(cwd);
    let path = Path::new(name.as_ref());
    let base = open_dir(Path::new("/")).map_err(|_| Error::Denied)?;
    let dir = open_beneath(&base, path.strip_prefix("/").map_err(|_| Error::Denied)?)
        .map_err(|_| Error::Denied)?;
    if stat_of(&dir).map_err(|_| Error::Denied)?.kind != Kind::Dir {
        return Err(Error::Denied);
    }
    Ok(dir)
}

struct Document {
    dir: File,
    relative: PathBuf,
    file: File,
    stat: Stat,
}

fn regular(dir: &File, rel: &Path) -> Result<(File, Stat)> {
    let expected = stat_beneath(dir, rel).map_err(|_| Error::Unavailable)?;
    if expected.kind == Kind::Link {
        return Err(Error::Symlink);
    }
    if expected.kind != Kind::File {
        return Err(Error::Denied);
    }
    let file = open_beneath(dir, rel).map_err(|_| Error::Denied)?;
    if stat_of(&file).ok() != Some(expected) {
        return Err(Error::Changed);
    }
    Ok((file, expected))
}

fn relative_to_root(binding: &Binding, path: &Path) -> Result<PathBuf> {
    let name = domain::path_name(path.to_str().ok_or(Error::Denied)?);
    let cwd = domain::path_name(&binding.directory.cwd);
    Path::new(name.as_ref())
        .strip_prefix(cwd.as_ref())
        .map(Path::to_owned)
        .map_err(|_| Error::Denied)
}

impl Document {
    fn open(binding: &Binding, path: &str) -> Result<Self> {
        let cwd = &binding.directory.cwd;
        let dir = root_dir(cwd)?;
        let relative = relative_to_root(binding, Path::new(path))?;
        if !relative
            .components()
            .all(|c| matches!(c, Component::Normal(_)))
        {
            return Err(Error::Denied);
        }
        let (file, stat) = regular(&dir, &relative)?;
        Ok(Self {
            dir,
            relative,
            file,
            stat,
        })
    }

    fn prefix(&self) -> Result<Vec<u8>> {
        let count = self.stat.len.min(TEXT_LIMIT) as usize;
        let mut bytes = vec![0; count];
        (&self.file)
            .read_exact(&mut bytes)
            .map_err(|_| Error::Changed)?;
        Ok(bytes)
    }

    fn complete(&self, mut prefix: Vec<u8>, limit: u64) -> Result<Vec<u8>> {
        if self.stat.len > limit {
            return Err(Error::TooLarge);
        }
        let offset = prefix.len();
        prefix.resize(self.stat.len as usize, 0);
        (&self.file)
            .read_exact(&mut prefix[offset..])
            .map_err(|_| Error::Changed)?;
        Ok(prefix)
    }

    fn version(&self, launch: Uuid, binding: &Binding, bytes: &[u8]) -> Result<String> {
        let mut hash = Sha256::new();
        hash.update(launch.as_bytes());
        let root = stat_of(&self.dir).map_err(|_| Error::Changed)?;
        hash.update(root.dev.to_le_bytes());
        hash.update(root.ino.to_le_bytes());
        hash.update(format!("{binding:?} {:?} {:?}", self.relative, self.stat));
        hash.update(bytes);
        Ok(format!("{:x}", hash.finalize()))
    }

    fn unchanged(&self, binding: &Binding, path: &str) -> bool {
        let Ok(current) = Self::open(binding, path) else {
            return false;
        };
        let (Ok(before), Ok(after)) = (stat_of(&self.dir), stat_of(&current.dir)) else {
            return false;
        };
        (before.dev, before.ino) == (after.dev, after.ino)
            && current.stat == self.stat
            && stat_of(&self.file).ok() == Some(self.stat)
    }
}

#[cfg(test)]
mod tests;
