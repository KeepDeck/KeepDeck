//! An operation names work, never its author. The owner checks the original
//! grant for this exact operation, including the current workspace instance.
pub mod anchor;
use anchor::Anchor;
use serde::Serialize;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub enum Source {
    Git {
        repository: String,
        worktree: String,
    },
    Artifact {
        slug: String,
        generation: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub enum Presentation {
    Git { snapshot: String },
    Artifact { version: u32 },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resource {
    pub workspace: String,
    /// Changes at every load. Only the access check uses this value.
    pub instance: String,
    pub source: Source,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub resource: Resource,
    pub presentation: Presentation,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    pub review_uid: String,
    pub message_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    /// None opens a parallel review. Some adds a separate private thread.
    Create {
        review_uid: Option<String>,
        /// The source owner verifies the selection against the exact target.
        anchor: Option<Anchor>,
        key: String,
        body: String,
    },
    Edit {
        message: Message,
        expected_version: u32,
        key: String,
        body: String,
    },
    /// None selects the latest revision.
    Read {
        message: Message,
        version: Option<u32>,
    },
    /// Latest revisions of this author's unpublished drafts on this presentation.
    List,
    /// An unordered set of exact revisions from one presentation and round.
    Publish {
        review_uid: String,
        round: u32,
        selected: Vec<Revision>,
        key: String,
    },
    /// Public messages on the authorized presentation only.
    Published { review_uid: String },
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Revision {
    pub message_id: String,
    pub version: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Publication {
    pub id: String,
    pub review_uid: String,
    pub round: u32,
    /// Permanent within the workspace.
    pub number: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Author {
    User,
    Agent { assignment_uuid: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PublishedMessage {
    pub publication_id: String,
    pub author: Author,
    pub revision: Draft,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Operation {
    Draft {
        target: Box<Target>,
        request: Request,
    },
    /// Reserved for lifecycle cleanup through the trusted owner.
    ForgetWorkspace { workspace: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Draft {
    pub message: Message,
    pub thread_id: String,
    /// Original selection, shared by every revision of the thread.
    pub anchor: Option<Anchor>,
    pub round: u32,
    pub version: u32,
    pub body: String,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Reply {
    Draft(Draft),
    Drafts(Vec<Draft>),
    Publication(Publication),
    Published {
        number: u32,
        messages: Vec<PublishedMessage>,
    },
    Forgotten,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    Denied,
    Invalid,
    Missing,
    Conflict,
    Unavailable,
}
