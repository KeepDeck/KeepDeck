//! A grant is a generation of one library entry. Neither the name of
//! a replacement file nor a reference copied from another row conveys access.
use keepdeck_fsm::{stay, to, Next};
use std::collections::BTreeMap;

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub(crate) enum Status {
    #[default]
    Ready,
    More(Vec<String>),
    Expired,
    Closed,
}

pub(crate) enum Event {
    Refused(Option<Vec<String>>),
    Remove,
}

pub(crate) enum Effect {
    Close,
}

pub(crate) fn update(status: &Status, event: Event) -> Next<Status, Effect> {
    match (status, event) {
        (Status::Closed, _) => stay(),
        (_, Event::Remove) => to(Status::Closed).run(Effect::Close),
        (Status::Expired, _) => stay(),
        (_, Event::Refused(None)) => to(Status::Expired).run(Effect::Close),
        (_, Event::Refused(Some(extra))) => to(Status::More(extra)),
    }
}

#[derive(serde::Deserialize)]
pub(crate) struct Entry {
    pub transport: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    #[serde(rename = "bearerToken")]
    bearer_token: Option<String>,
    pub oauth: Option<String>,
}

impl Entry {
    pub fn matches(&self, id: &str, url: &str) -> bool {
        self.transport == "http"
            && self.oauth.as_deref() == Some(id)
            && self.url == url
            && self.bearer_token.is_none()
            && !self.headers.keys().any(|key| {
                ["authorization", "host", "proxy-authorization"]
                    .iter()
                    .any(|reserved| reserved.eq_ignore_ascii_case(key.trim()))
            })
    }
}

/// The file open when a human began signing in. The bytes stay in the
/// host. An unchanged file can move to another name in the same scope.
#[derive(Default)]
pub(crate) enum Original {
    #[default]
    New,
    Existing {
        name: String,
        bytes: Vec<u8>,
    },
}

impl Original {
    pub fn matches(&self, name: &str, content: Option<&[u8]>) -> bool {
        match self {
            Self::New => content.is_none(),
            Self::Existing { name: was, bytes } => was == name && Some(bytes.as_slice()) == content,
        }
    }
}

/// Only a full snapshot can establish absence. A surviving reference (even
/// under another name) retires the cleanup intent without touching the grant.
#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct Cleanup {
    pub id: String,
    pub server: String,
    pub expected_row: Option<[u8; 32]>,
}

#[derive(Default)]
pub(crate) struct Snapshot {
    pub rows: BTreeMap<String, [u8; 32]>,
    pub referenced: std::collections::BTreeSet<String>,
}

pub(crate) enum Action {
    RemoveFile,
    ClearIntent,
}

pub(crate) fn recover(intent: &Cleanup, scope: &Snapshot) -> Next<Cleanup, Action> {
    let next = stay();
    if scope.referenced.contains(&intent.id) {
        next.run(Action::ClearIntent)
    } else if scope.rows.get(&intent.server).copied() == intent.expected_row {
        next.run(Action::RemoveFile).run(Action::ClearIntent)
    } else {
        next
    }
}
