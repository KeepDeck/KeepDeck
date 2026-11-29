//! The head of the queue, judged against the files as they stand: answered
//! at once, or written. A write is judged by the same checks a file is read
//! by, so a write is refused in exactly the code the file would be.
//!
//! Who asks is judged first. The person composes any role. An agent only
//! creates one, and only when its own role grants making roles: within what
//! that role grants, and never under the id of a role a pane still holds
//! after the catalog lost it — made again, it would hand that holder powers
//! the person never gave it. Editing and removing are the person's.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;
use ts_rs::TS;

use super::{Ask, Caller, Change, Effect, Folder, Outcome, State, Writing};
use crate::domain::builtin::built_in;
use crate::domain::catalog::{merge, own_role, pseudonym_of};
use crate::domain::check::{id_of, id_problem, label_fits, texts_problem, IdProblem, TextProblem};
use crate::domain::file::{content_of, read_entry, Entry, FolderFault};
use crate::domain::role::{Capability, Grants, PowerRefusal, RoleTexts, Shape};
use crate::domain::roster::{named, seat_grants};

/// Why an ask was not done.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase", tag = "kind", content = "code")]
#[ts(export, export_to = "roles/")]
pub enum Refusal {
    /// The folder could not be read when the catalog started, so nothing is
    /// written: a write could replace a file nobody saw.
    FolderUnreadable,
    /// The label is outside the grammar every label is written in: Latin
    /// letters, digits, spaces and hyphens.
    BadLabel,
    /// The id a new role's label makes cannot name one.
    BadId(IdProblem),
    /// The id a new role's label makes is a built-in's, or a file's — one
    /// that briefs nobody included, in any spelling, since a folder may not
    /// tell spellings apart.
    Taken,
    /// The catalog has no role of that id to edit.
    NoSuchRole,
    /// A file under another spelling of the id stands in the folder, named
    /// here: a folder that does not tell spellings apart would take the
    /// edit into that file and keep its name, so the edit would never
    /// apply. It goes first.
    OtherSpelling { file: String },
    /// A built-in is edited in its texts only: what it IS stays the deck's.
    BuiltInShape,
    /// The role asked to implement a pseudonym no built-in has: only a
    /// built-in's is implemented, any other declared.
    UnknownPseudonym,
    BadTexts(TextProblem),
    /// The folder did not take the write, and why.
    WriteFailed { fault: FolderFault },
    /// An agent asked for a role its powers do not reach: its own role does
    /// not grant making roles, or the role asked for would grant what its
    /// own does not.
    Power(PowerRefusal),
    /// An agent asked for a role under an id a pane holds, the catalog
    /// having lost it.
    Held,
    /// An agent asked to edit or remove a role: that is the person's.
    PersonOnly,
}

/// The write an ask that passed comes to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Write {
    Put { id: String, content: String },
    Delete { id: String },
}

impl Write {
    /// `entries` as they are once this write landed — what the next read
    /// would find.
    pub(super) fn apply(&self, entries: &mut BTreeMap<String, Entry>) {
        match self {
            Write::Put { id, content } => {
                entries.insert(id.clone(), read_entry(content.as_bytes()));
            }
            Write::Delete { id } => {
                entries.remove(id);
            }
        }
    }
}

/// Judge the queue's head while nothing is being written and the folder was
/// read: an ask answered at once lets the next one be judged.
pub(super) fn advance(state: &mut State, effects: &mut Vec<Effect>) {
    while state.writing.is_none() {
        let verdict = match &state.folder {
            Folder::Unread => return,
            Folder::Unreadable { .. } => Verdict::Answer(Err(Refusal::FolderUnreadable)),
            Folder::Known { entries, .. } => match state.waiting.front() {
                Some(ask) => judge(entries, &ask.caller, &ask.change),
                None => return,
            },
        };
        let Some(Ask { request, .. }) = state.waiting.pop_front() else {
            return;
        };
        match verdict {
            Verdict::Answer(outcome) => effects.push(Effect::Answer { request, outcome }),
            Verdict::Write(write) => state.writing = Some(Writing { request, write, written: false }),
        }
    }
}

enum Verdict {
    Answer(Outcome),
    Write(Write),
}

/// An agent that asks, as the files stand: what its own seat's role grants,
/// and the ids of the roles the deck's panes hold — read off their seats as
/// text, so a role the catalog has lost is still named.
struct Agent {
    grants: Grants,
    held: BTreeSet<String>,
}

fn judge(entries: &BTreeMap<String, Entry>, caller: &Caller, change: &Change) -> Verdict {
    let agent = match caller {
        Caller::Person => None,
        // As the files stand at the head of the queue, not as they stood
        // when the ask was made.
        Caller::Agent { seat, held } => Some(Agent { grants: seat_grants(&merge(entries).roles, seat), held: held.iter().map(|held| named(held).id).collect() }),
    };
    // What an agent may ask is named, not what it may not: a kind of change
    // added later is the person's until someone decides otherwise.
    if agent.is_some() && !matches!(change, Change::Create { .. }) {
        return Verdict::Answer(Err(Refusal::PersonOnly));
    }
    match change {
        Change::Create { texts, shape } => {
            if let Some(Err(refusal)) = agent.as_ref().map(|agent| agent.grants.require(Capability::CreateRoles)) {
                return Verdict::Answer(Err(Refusal::Power(refusal)));
            }
            // The label first: it names the role, as a file's name is read
            // before its bytes.
            let texts = texts.tidied();
            if let Some(refusal) = label_refusal(&texts.label) {
                return Verdict::Answer(Err(refusal));
            }
            let id = id_of(&texts.label);
            if let Some(problem) = id_problem(&id) {
                return Verdict::Answer(Err(Refusal::BadId(problem)));
            }
            if built_in(&id).is_some() || entries.keys().any(|held| held.eq_ignore_ascii_case(&id)) {
                return Verdict::Answer(Err(Refusal::Taken));
            }
            if let Some(agent) = &agent {
                // In any spelling, as `Taken` is judged: an id is an address.
                if agent.held.iter().any(|held| held.eq_ignore_ascii_case(&id)) {
                    return Verdict::Answer(Err(Refusal::Held));
                }
                if let Err(refusal) = agent.grants.hand_on(&shape.grants) {
                    return Verdict::Answer(Err(Refusal::Power(refusal)));
                }
            }
            put(id, &texts, Some(shape))
        }
        Change::Edit { id, texts, grants } => {
            let id = address(id);
            if let Some(file) = entries.keys().find(|held| **held != id && held.eq_ignore_ascii_case(&id)) {
                return Verdict::Answer(Err(Refusal::OtherSpelling { file: file.clone() }));
            }
            let shape = if built_in(&id).is_some() {
                if grants.is_some() {
                    return Verdict::Answer(Err(Refusal::BuiltInShape));
                }
                None
            } else {
                match entries.get(&id).map(|entry| own_role(&id, entry)) {
                    // Where it seats its holders stays as its file has it.
                    Some(Ok(own)) => Some(Shape { place: own.shape.place, grants: grants.clone().unwrap_or(own.shape.grants) }),
                    _ => return Verdict::Answer(Err(Refusal::NoSuchRole)),
                }
            };
            let texts = texts.tidied();
            if let Some(refusal) = label_refusal(&texts.label) {
                return Verdict::Answer(Err(refusal));
            }
            put(id, &texts, shape.as_ref())
        }
        Change::Remove { id } if entries.contains_key(id) => Verdict::Write(Write::Delete { id: id.clone() }),
        Change::Remove { .. } => Verdict::Answer(Ok(())),
    }
}

/// Why a label cannot be written, or none when it can: there is none, or
/// it is outside the grammar — asked of every label a write puts down, and
/// of no file read.
fn label_refusal(label: &str) -> Option<Refusal> {
    if label.is_empty() {
        return Some(Refusal::BadTexts(TextProblem::NoLabel));
    }
    (!label_fits(label)).then_some(Refusal::BadLabel)
}

/// The file of `id` with `texts`, tidied as a file is read — or why it
/// could not be read back: a pseudonym no built-in has, or texts that
/// cannot brief anyone, in the order a file is read.
fn put(id: String, texts: &RoleTexts, shape: Option<&Shape>) -> Verdict {
    if shape.is_some_and(|shape| pseudonym_of(&id, &shape.place).is_none()) {
        return Verdict::Answer(Err(Refusal::UnknownPseudonym));
    }
    match texts_problem(texts) {
        Some(problem) => Verdict::Answer(Err(Refusal::BadTexts(problem))),
        None => Verdict::Write(Write::Put { id, content: content_of(texts, shape) }),
    }
}

/// A role's id as an address is typed.
fn address(id: &str) -> String {
    id.trim().to_lowercase()
}
