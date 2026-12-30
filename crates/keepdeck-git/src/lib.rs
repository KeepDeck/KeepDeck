//! `keepdeck-git` — git worktree provisioning for KeepDeck agent isolation.
//!
//! Each agent runs in its own git worktree (its own branch + working directory,
//! sharing the repository's object store), so a fleet of agents can work the
//! same repo in parallel without colliding on files or git state.
//!
//! This crate is the domain layer: pure Rust with NO external crates and NO
//! Tauri dependency. It shells out to the user's `git` through a shared
//! command builder and keeps everything else — branch-name sanitization,
//! `--porcelain` parsing — as pure, unit-tested logic. Orchestration concerns
//! (per-repo locking, the agent→worktree registry, persistence, reconcile) live
//! in the delivery layer that consumes this crate, not here.
//!
//! Some private state needs direct filesystem access. The `exclude` module
//! reads `.git` layout (`gitdir:`/`commondir`) and edits `info/exclude` with
//! direct std::fs — git ships no plumbing command for editing that file, and
//! the byte-fidelity contract (the user's file is theirs) demands we own the
//! write. `project` reads the same layout through it, to tell which project
//! a folder is part of without running git once per folder. `operation`
//! reads bounded worktree markers that Git does not expose as refs.

mod cmd;
mod error;
mod guard;
#[cfg(test)]
#[path = "../tests/support/mod.rs"]
mod support;
#[cfg(unix)]
mod trusted;

pub mod blob;
pub mod branch;
#[cfg(unix)]
pub mod checkout;
#[cfg(unix)]
pub mod commit;
pub mod compare;
#[cfg(unix)]
pub mod conflict;
pub mod diff;
pub mod exclude;
pub mod fork;
pub mod graph;
pub mod head;
#[cfg(unix)]
pub mod index;
pub mod layout;
pub mod log;
#[cfg(unix)]
pub mod operation;
pub mod project;
pub mod provenance;
#[cfg(unix)]
pub mod reflog;
pub mod refs;
pub mod repo;
#[cfg(unix)]
pub mod snapshot;
pub mod status;
#[cfg(unix)]
pub mod submodule;
#[cfg(unix)]
pub mod tree;
pub mod worktree;
pub mod worktree_base;

pub use cmd::spawns;
pub use error::GitError;
pub use head::Head;
pub use log::Commit;
pub use status::{RepoStatus, StatusEntry};
pub use worktree::WorktreeInfo;
