//! One synchronous transaction. Its subject is fixed at admission. A new
//! grant, even one for that same subject, cannot substitute for the original.
use keepdeck_discussions_api::anchor::{Anchor, Comparison};
use keepdeck_discussions_api::{
    Draft, Failure, Message, Operation, Presentation, Publication, PublishedMessage, Reply,
    Request, Revision, Source,
};
use keepdeck_fsm::{stay, to, Next};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Subject {
    User,
    Agent { assignment_uuid: String },
    Lifecycle,
}

/// The host binds a grant to the original caller, live session, generation,
/// instance, resource and operation. Every lock must check that binding,
/// cancellation, expiry and the forgotten-workspace gate. Revocation and
/// deletion synchronize on the same lock, including revoke then regrant.
/// A create grant also binds the selection verified by the source owner.
/// Only lifecycle can obtain the cleanup grant for a forgotten workspace.
pub trait Authority {
    type Grant;
    type Guard<'a>
    where
        Self: 'a;

    fn lock<'a>(
        &'a self,
        grant: &'a Self::Grant,
        operation: &Operation,
    ) -> Option<(Subject, Self::Guard<'a>)>;
}

pub(crate) enum State {
    New,
    Reading(Subject),
    Prepared(Subject),
    Committed(Subject),
    Closed,
}

pub(crate) enum Event<'a> {
    Begin(&'a Operation, Subject),
    Loaded(&'a Operation, Facts),
    Commit(Subject),
    Deliver(Subject),
}

/// Private lookups select only the caller's rows at the target.
pub(crate) struct Candidate {
    pub revision: Revision,
    pub published: bool,
}

pub(crate) enum Facts {
    Previous {
        draft: Draft,
        opened_review: bool,
    },
    Review {
        round: Option<u32>,
        git_source: Option<Comparison>,
    },
    Message(Option<Draft>),
    List(Vec<Draft>),
    Published(Vec<PublishedMessage>, Option<u32>),
    Selection {
        current: Option<u32>,
        found: Vec<Candidate>,
    },
    Replay(Option<(Publication, Vec<Revision>)>),
    AlreadyPublished,
    Cleanup,
}

pub(crate) enum Write {
    Create {
        review_uid: Option<String>,
        round: u32,
        version: u32,
    },
    Edit {
        message: Message,
        thread_id: String,
        round: u32,
        version: u32,
    },
}

pub(crate) enum Effect {
    Inspect,
    Append {
        write: Write,
        anchor: Option<Anchor>,
        key: String,
        body: String,
    },
    Publish,
    Delete,
    Answer(Result<Reply, Failure>),
    Commit,
    Deliver,
}

pub(crate) fn update(state: &State, event: Event<'_>) -> Next<State, Effect> {
    match (state, event) {
        (State::New, Event::Begin(operation, subject)) => {
            let allowed = matches!(
                (&subject, operation),
                (
                    Subject::User | Subject::Agent { .. },
                    Operation::Draft { .. }
                ) | (Subject::Lifecycle, Operation::ForgetWorkspace { .. })
            );
            if !allowed {
                return stay();
            }
            let effect = if valid(operation) {
                Effect::Inspect
            } else {
                Effect::Answer(Err(Failure::Invalid))
            };
            to(State::Reading(subject)).run(effect)
        }
        (State::Reading(subject), Event::Loaded(operation, facts)) => {
            let effect = match operation {
                Operation::Draft { request, .. } => decide(request, facts),
                Operation::ForgetWorkspace { .. } => Effect::Delete,
            };
            to(State::Prepared(subject.clone())).run(effect)
        }
        (State::Prepared(subject), Event::Commit(now)) if *subject == now => {
            to(State::Committed(now)).run(Effect::Commit)
        }
        (
            State::Reading(subject) | State::Prepared(subject) | State::Committed(subject),
            Event::Deliver(now),
        ) if *subject == now => to(State::Closed).run(Effect::Deliver),
        _ => stay(),
    }
}

/// The shared Git snapshot is the lowercase hex of the full comparison.
/// Provenance and the right to select these lines belong to the source owner.
pub(crate) fn valid_anchor(anchor: &Anchor, presentation: &Presentation) -> bool {
    if !anchor.valid() {
        return false;
    }
    match (anchor, presentation) {
        (Anchor::ArtifactV1(_), Presentation::Artifact { .. }) => true,
        (Anchor::GitV1(git), Presentation::Git { snapshot }) => {
            const HEX: &[u8] = b"0123456789abcdef";
            git.comparison
                .iter()
                .flat_map(|&byte| [HEX[usize::from(byte >> 4)], HEX[usize::from(byte & 15)]])
                .eq(snapshot.bytes())
        }
        _ => false,
    }
}

fn valid(operation: &Operation) -> bool {
    let (target, request) = match operation {
        Operation::ForgetWorkspace { workspace } => return !workspace.is_empty(),
        Operation::Draft { target, request } => (target, request),
    };
    let resource = &target.resource;
    if resource.workspace.is_empty() || resource.instance.is_empty() {
        return false;
    }
    let presented = match (&resource.source, &target.presentation) {
        (
            Source::Git {
                repository,
                worktree,
            },
            Presentation::Git { snapshot },
        ) => !repository.is_empty() && !worktree.is_empty() && !snapshot.is_empty(),
        (Source::Artifact { slug, generation }, Presentation::Artifact { version }) => {
            !slug.is_empty() && !generation.is_empty() && *version > 0
        }
        _ => false,
    };
    presented
        && match request {
            Request::Create { key, anchor, .. } => {
                !key.is_empty()
                    && anchor
                        .as_ref()
                        .is_none_or(|a| valid_anchor(a, &target.presentation))
            }
            Request::Edit { key, .. } => !key.is_empty(),
            Request::Read { version, .. } => version.is_none_or(|v| v > 0),
            Request::List => true,
            Request::Published { review_uid } => !review_uid.is_empty(),
            Request::Publish {
                review_uid,
                round,
                selected,
                key,
            } => {
                let mut ids = std::collections::BTreeSet::new();
                !review_uid.is_empty()
                    && *round > 0
                    && !key.is_empty()
                    && !selected.is_empty()
                    && selected.iter().all(|v| {
                        !v.message_id.is_empty() && v.version > 0 && ids.insert(&v.message_id)
                    })
            }
        }
}

fn decide(request: &Request, facts: Facts) -> Effect {
    use Effect::Answer;
    match (request, facts) {
        // Replays precede the optimistic version check. They return exactly
        // the original revision, even if a later edit has already landed.
        (
            request,
            Facts::Previous {
                draft,
                opened_review,
            },
        ) => {
            let same = match request {
                Request::Create {
                    review_uid,
                    body,
                    anchor,
                    ..
                } => {
                    draft.version == 1
                        && *anchor == draft.anchor
                        && *body == draft.body
                        && opened_review == review_uid.is_none()
                        && review_uid
                            .as_ref()
                            .is_none_or(|uid| *uid == draft.message.review_uid)
                }
                Request::Edit {
                    message,
                    expected_version,
                    body,
                    ..
                } => {
                    draft.version > 1
                        && *body == draft.body
                        && *message == draft.message
                        && *expected_version == draft.version - 1
                }
                _ => false,
            };
            Answer(if same {
                Ok(Reply::Draft(draft))
            } else {
                Err(Failure::Conflict)
            })
        }
        (
            Request::Create {
                review_uid,
                key,
                body,
                anchor,
            },
            Facts::Review { round, git_source },
        ) => {
            let round = match (review_uid, round) {
                (Some(_), Some(round)) => round,
                (None, None) => 1,
                _ => return Answer(Err(Failure::Missing)),
            };
            if let (Some(Anchor::GitV1(git)), Some(existing)) = (anchor, git_source) {
                if git.source != existing {
                    return Answer(Err(Failure::Conflict));
                }
            }
            Effect::Append {
                anchor: anchor.clone(),
                write: Write::Create {
                    review_uid: review_uid.clone(),
                    round,
                    version: 1,
                },
                key: key.clone(),
                body: body.clone(),
            }
        }
        (
            Request::Edit {
                expected_version,
                key,
                body,
                ..
            },
            Facts::Message(Some(current)),
        ) => {
            if current.version != *expected_version || current.version == u32::MAX {
                return Answer(Err(Failure::Conflict));
            }
            let write = Write::Edit {
                message: current.message,
                thread_id: current.thread_id,
                round: current.round,
                version: current.version + 1,
            };
            Effect::Append {
                anchor: current.anchor,
                write,
                key: key.clone(),
                body: body.clone(),
            }
        }
        (Request::Read { .. }, Facts::Message(Some(draft))) => Answer(Ok(Reply::Draft(draft))),
        (_, Facts::Message(None)) => Answer(Err(Failure::Missing)),
        (Request::List, Facts::List(drafts)) => Answer(Ok(Reply::Drafts(drafts))),
        (Request::Edit { .. }, Facts::AlreadyPublished) => Answer(Err(Failure::Conflict)),
        (Request::Publish { selected, .. }, Facts::Replay(replay)) => {
            let Some((receipt, saved)) = replay else {
                return Answer(Err(Failure::Conflict));
            };
            let mut requested = selected.clone();
            requested.sort_unstable();
            if requested == saved {
                Answer(Ok(Reply::Publication(receipt)))
            } else {
                Answer(Err(Failure::Conflict))
            }
        }
        (
            Request::Publish {
                round, selected, ..
            },
            Facts::Selection { current, found },
        ) => {
            if found.len() != selected.len() {
                return Answer(Err(Failure::Missing));
            }
            if current != Some(*round)
                || found
                    .iter()
                    .zip(selected)
                    .any(|(row, expected)| row.published || row.revision != *expected)
            {
                return Answer(Err(Failure::Conflict));
            }
            Effect::Publish
        }
        (Request::Published { .. }, Facts::Published(messages, Some(number)))
            if !messages.is_empty() =>
        {
            Answer(Ok(Reply::Published { number, messages }))
        }
        (Request::Published { .. }, Facts::Published(..)) => Answer(Err(Failure::Missing)),
        _ => Answer(Err(Failure::Unavailable)),
    }
}
