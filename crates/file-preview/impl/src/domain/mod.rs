//! One short-lived machine per request. A later attachment to the same
//! directory cannot finish a read admitted by the old one.
pub(crate) mod page;
#[cfg(any(target_os = "macos", test))]
pub(crate) mod pdf;
pub mod project_access;
pub mod text;

use keepdeck_fsm::{stay, to, Next};
use keepdeck_lifecycle_api::{LiveDirectory, LiveRoots};
use serde::Serialize;
use text::{decode_text, FsFile};
use ts_rs::TS;

pub const TEXT_LIMIT: u64 = 1024 * 1024;
pub const IMAGE_LIMIT: u64 = 8 * TEXT_LIMIT;
pub(crate) const SIDE: u32 = 8192;
pub(crate) const PIXELS: u64 = 8_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "filePreview/")]
#[serde(rename_all = "camelCase")]
pub enum PreviewFailure {
    Denied,
    Symlink,
    Changed,
    Unavailable,
    Unsupported,
    TooLarge,
    Invalid,
    Locked,
    Cancelled,
    Busy,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "filePreview/")]
#[serde(rename_all = "camelCase")]
pub enum PreviewKind {
    Text,
    Binary,
    Image,
    Pdf,
}

#[derive(Debug, Serialize, TS)]
#[ts(export, export_to = "filePreview/")]
pub struct PreviewOpen {
    pub file: FsFile,
    pub kind: PreviewKind,
    pub version: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize, TS)]
#[ts(export, export_to = "filePreview/")]
#[serde(rename_all = "camelCase")]
pub enum PreviewMode {
    Html,
    Image,
    Pdf { page: u32, width: u32 },
}

#[derive(Debug, Serialize, TS)]
#[ts(export, export_to = "filePreview/")]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum PreviewRender {
    Html {
        html: String,
    },
    Image {
        src: String,
        width: u32,
        height: u32,
    },
    Pdf {
        src: String,
        width: u32,
        height: u32,
        page: u32,
        pages: u32,
    },
}

pub struct Raster {
    pub src: String,
    pub width: u32,
    pub height: u32,
}

pub(crate) fn kind(bytes: &[u8]) -> Option<PreviewKind> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n")
        || bytes.starts_with(b"\xff\xd8\xff")
        || bytes.starts_with(b"GIF87a")
        || bytes.starts_with(b"GIF89a")
        || (bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP"))
    {
        Some(PreviewKind::Image)
    } else if bytes.starts_with(b"%PDF-") {
        Some(PreviewKind::Pdf)
    } else {
        None
    }
}

pub(crate) fn opened(path: String, bytes: Vec<u8>, size: u64, version: String) -> PreviewOpen {
    let truncated = size > bytes.len() as u64;
    let (kind, text, read_bytes) = match kind(&bytes) {
        Some(kind) => (kind, None, bytes.len() as u64),
        None => {
            let decoded = decode_text(bytes, truncated);
            (
                if decoded.is_binary {
                    PreviewKind::Binary
                } else {
                    PreviewKind::Text
                },
                decoded.text,
                decoded.read_bytes,
            )
        }
    };
    PreviewOpen {
        file: FsFile {
            path,
            is_binary: text.is_none(),
            text,
            size,
            truncated,
            read_bytes,
        },
        kind,
        version,
    }
}

/// The assignment seen at the gesture can only narrow the native grant.
#[derive(serde::Deserialize, TS)]
#[ts(export, export_to = "filePreview/")]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PreviewTarget {
    pub project: String,
    pub instance: String,
    pub team: Option<String>,
    #[ts(type = "number")]
    pub assigned_at: u64,
    /// The directory of a pane whose team has moved on. Absent for project
    /// folders and for teams, and in requests written before it existed.
    #[serde(default)]
    #[ts(optional)]
    pub start: Option<String>,
}

impl PreviewTarget {
    fn matches(&self, binding: &Binding) -> bool {
        self.project == binding.project
            && self.instance == binding.instance
            && self.team == binding.team
            && self.assigned_at == binding.directory.assigned_at
            && match &self.start {
                None => !binding.start,
                Some(cwd) => binding.start && root_name(cwd) == root_name(&binding.directory.cwd),
            }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize, Serialize)]
pub(crate) struct Binding {
    pub project: String,
    pub instance: String,
    pub team: Option<String>,
    pub directory: LiveDirectory,
    /// Held by panes alone, not by a project folder or a team.
    #[serde(default)]
    pub start: bool,
}

impl Binding {
    fn new(
        project: &keepdeck_lifecycle_api::ProjectId,
        instance: &str,
        team: Option<String>,
        directory: &LiveDirectory,
    ) -> Self {
        Self {
            project: project.0.clone(),
            instance: instance.to_owned(),
            team,
            directory: directory.clone(),
            start: false,
        }
    }
}

/// Only Darwin's fixed aliases are interchangeable with the names returned
/// by directory listings. User-controlled links never confer ownership.
pub(crate) fn path_name(path: &str) -> std::borrow::Cow<'_, str> {
    if cfg!(target_os = "macos")
        && path.starts_with('/')
        && matches!(path.split('/').nth(1), Some("tmp" | "var" | "etc"))
    {
        format!("/private{path}").into()
    } else {
        path.into()
    }
}

fn root_name(cwd: &str) -> std::borrow::Cow<'_, str> {
    path_name(cwd.trim_end_matches('/'))
}

// Input paths are absolute and normalized by the descriptor adapter.
// A project folder and the teams in it intentionally share one directory.
// A separate worktree, even a nested one, owns its own dependencies.
pub(crate) fn select(roots: &LiveRoots, path: &str) -> Result<Binding, PreviewFailure> {
    let path = path_name(path);
    let mut best = None;
    let mut depth = 0;
    for (id, project) in roots.0.iter() {
        let at_folder = |dir: &LiveDirectory| project.folders.values().any(|folder| root_name(&folder.cwd) == root_name(&dir.cwd));
        let teams = project
            .teams
            .iter()
            .filter(|(_, dir)| !at_folder(dir))
            .map(|(team, dir)| (Some(team.0.clone()), dir));
        for (team, directory) in project.folders.values().map(|folder| (None, folder)).chain(teams) {
            let root = root_name(&directory.cwd);
            if root.is_empty()
                || root.len() < depth
                || !path
                    .strip_prefix(root.as_ref())
                    .is_some_and(|tail| tail.starts_with('/'))
            {
                continue;
            }
            if root.len() == depth {
                best = None;
                continue;
            }
            depth = root.len();
            best = Some(Binding::new(id, &project.instance, team, directory));
        }
    }
    // A pane's own directory only adds a deeper root. At an equal path the
    // project folder or team found above decides, a conflict there included.
    let mut holder = None;
    for (id, project) in roots.0.iter() {
        for directory in project.starts.values() {
            let root = root_name(&directory.cwd);
            if root.len() < depth
                || (root.len() == depth && holder.is_none())
                || !path
                    .strip_prefix(root.as_ref())
                    .is_some_and(|tail| tail.starts_with('/'))
            {
                continue;
            }
            if root.len() == depth {
                // Two spellings in one project are the same directory.
                if holder != Some(id) {
                    best = None;
                }
                continue;
            }
            depth = root.len();
            holder = Some(id);
            best = Some(Binding {
                start: true,
                ..Binding::new(id, &project.instance, None, directory)
            });
        }
    }
    best.ok_or(PreviewFailure::Denied)
}

pub(crate) enum State {
    New,
    Reading(Binding),
    Done,
}
pub(crate) enum Event<'a> {
    Start(&'a LiveRoots, &'a str, Option<&'a PreviewTarget>),
    Finish(&'a LiveRoots, &'a str, bool),
    Cancel,
}
pub(crate) enum Effect {
    Read,
    Publish,
    Reject(PreviewFailure),
}

pub(crate) fn update(state: &State, event: Event<'_>) -> Next<State, Effect> {
    use PreviewFailure::*;
    let reject = |reason| to(State::Done).run(Effect::Reject(reason));
    match (state, event) {
        (State::New, Event::Start(roots, path, target)) => match select(roots, path) {
            Ok(binding) if target.is_some_and(|t| !t.matches(&binding)) => reject(Denied),
            Ok(binding) => to(State::Reading(binding)).run(Effect::Read),
            Err(error) => reject(error),
        },
        (State::Reading(binding), Event::Finish(roots, path, unchanged)) => {
            if select(roots, path).as_ref() != Ok(binding) {
                reject(Denied)
            } else if !unchanged {
                reject(Changed)
            } else {
                to(State::Done).run(Effect::Publish)
            }
        }
        (State::Done, _) => stay(),
        (_, Event::Cancel) => reject(Cancelled),
        _ => reject(Invalid),
    }
}
