//! One synchronous transaction. Its subject is fixed at admission. A new
//! grant, even one for that same subject, cannot substitute for the original.
pub(crate) mod input;
pub(crate) mod pair;
pub(crate) mod publication;
pub mod recipients;
pub(crate) mod round;
pub(crate) mod storage;
pub(crate) mod thread;
use keepdeck_discussions_api::anchor::{Anchor, Comparison};
use keepdeck_discussions_api::{
    Assignment, Author, Delivery, DeliveryStatus, DiscussionAt, DiscussionPage, DiscussionScope,
    Draft, Failure, GitProvenance, Message, Notice, Operation, Presentation, Publication,
    PublicationLookup, PublishedMessage, Reply, Request, ReviewRound, Revision, RoundChange, Slice,
    Source, Target,
};
use keepdeck_fsm::{stay, to, Next};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Subject {
    User,
    Agent { assignment_uuid: String },
    Lifecycle,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Presence {
    Ready,
    Stopped,
}

/// Returned synchronously by the receiving channel, never by the client.
pub enum Ack {
    Accepted { notice_id: String },
    Refused,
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

    /// Check the breakdown against the same snapshot pinned for delivery.
    fn storage_workspace_visible(&self, _guard: &Self::Guard<'_>, _workspace: &str) -> bool {
        false
    }

    /// Separate permission for this work, checked with the original grant at every gate.
    fn can_present(
        &self,
        _grant: &Self::Grant,
        _guard: &Self::Guard<'_>,
        _target: &Target,
        _review: &str,
    ) -> bool {
        false
    }

    /// Git facts come from the verified source, never the action payload.
    fn git_provenance<'a>(&self, _guard: &'a Self::Guard<'_>) -> Option<&'a GitProvenance> {
        None
    }

    /// Called outside the live authority guard. The transaction still
    /// serializes the round read with writes, and admission is rechecked.
    fn git_descends(&self, _grant: &Self::Grant, _older: &str, _newer: &str) -> Option<bool> {
        None
    }

    /// Resolve the requested recipients together under the commit guard.
    /// Return one entry per input, in input order. None marks a recipient without a route.
    fn recipient_presence<'r>(
        &self,
        _guard: &Self::Guard<'_>,
        _target: &Target,
        recipients: &'r [Author],
    ) -> Vec<(&'r Author, Option<Presence>)> {
        recipients
            .iter()
            .map(|recipient| (recipient, None))
            .collect()
    }

    /// The caller is the recipient, authenticated at this gate. A channel
    /// must accept at most once per notice ID and acknowledge repeats.
    /// No waiting, callbacks to the store or live agent startup.
    fn notify(
        &self,
        _grant: &Self::Grant,
        _guard: &Self::Guard<'_>,
        _notice: &Notice,
    ) -> Option<Ack> {
        None
    }
}

impl Subject {
    pub(crate) fn is_implementer(&self, assignment: Option<&Assignment>) -> bool {
        match self {
            Self::User => true,
            Self::Agent { assignment_uuid } => {
                assignment.and_then(|a| a.assignment_uuid.as_ref()) == Some(assignment_uuid)
            }
            Self::Lifecycle => false,
        }
    }

    pub(crate) fn may_use(&self, assignment: Option<&Assignment>, epoch: Option<&str>) -> bool {
        self.is_implementer(assignment)
            && (self == &Self::User || assignment.map(|a| a.epoch.as_str()) == epoch)
    }
}

/// The same assignment must still authorize the operation at the store
/// and when a caller hands its encoded answer to the transport.
pub fn implementer(request: &Request) -> Option<(&str, Option<&str>)> {
    match request {
        Request::Present {
            current,
            assignment_epoch,
            ..
        }
        | Request::PreviewRound {
            current,
            assignment_epoch,
        }
        | Request::Transition {
            current,
            assignment_epoch,
            action: keepdeck_discussions_api::ThreadAction::Ready,
            ..
        } => Some((&current.review_uid, assignment_epoch.as_deref())),
        _ => None,
    }
}

pub(crate) enum State {
    New,
    Reading(Subject),
    Notifying(Subject),
    Prepared(Subject),
    Committed(Subject),
    Closed,
}

pub(crate) enum Event<'a> {
    Begin(&'a Operation, Subject),
    Loaded(&'a Operation, Facts),
    Acknowledged(Box<Delivery>, Ack),
    Commit(Subject, &'a Operation, Option<storage::Growth>),
    Deliver(Subject),
}

/// Private lookups select only the caller's rows at the target.
pub(crate) struct Candidate {
    pub revision: Revision,
    pub is_reply: bool,
    pub published: bool,
    pub editing: bool,
}

pub(crate) struct PublicationReplay {
    pub publication: Publication,
    pub selected: Vec<Revision>,
    pub recipients: Vec<Author>,
    pub message: Option<String>,
}

pub(crate) enum Facts {
    Input(input::Observed),
    Assignment {
        latest: u32,
        epoch: Option<String>,
    },
    Storage(storage::Usage),
    Catalog(Vec<keepdeck_discussions_api::ReviewSummary>, Option<u32>),
    Discussions(keepdeck_discussions_api::Discussions),
    DiscussionsAt(keepdeck_discussions_api::DiscussionsAt),
    DiscussionPlaces(keepdeck_discussions_api::DiscussionPlaces),
    /// The page before was read from another state.
    DiscussionsMoved,
    OpenDiscussions(keepdeck_discussions_api::DiscussionTotals),
    DiscussedReviews(keepdeck_discussions_api::DiscussedReviews),
    History(keepdeck_discussions_api::Review),
    Talk(keepdeck_discussions_api::Talk),
    LinkedRoot,
    NoticeThread {
        task_uids: Vec<String>,
        root: Box<PublishedMessage>,
        replies: Vec<PublishedMessage>,
        next: Option<i64>,
    },
    Thread(thread::Current),
    Recorded(Option<keepdeck_discussions_api::Decision>),
    Presentation(Box<round::Candidate>),
    RoundSource(Option<GitProvenance>),
    CurrentRoundSource {
        latest: u32,
        presentation: Presentation,
        provenance: Option<GitProvenance>,
    },
    Presented(Option<u32>),
    Root {
        round: u32,
        /// The latest round shows what this operation is about.
        same: bool,
        anchor: Option<Anchor>,
    },
    Missing,
    Previous {
        draft: Draft,
        opened_review: bool,
    },
    Review {
        round: Option<u32>,
        git_source: Option<Comparison>,
    },
    Message {
        draft: Draft,
        latest_round: u32,
        published: bool,
    },
    List(Vec<Draft>, Option<u32>),
    Removal {
        version: u32,
        discarded: bool,
        published: bool,
        editing: bool,
    },
    Discarded,
    Comment {
        /// The caller wrote this very message.
        own: bool,
        deleted: bool,
    },
    Published(Vec<PublishedMessage>, Option<u32>),
    Selection {
        /// The caller has the code of this round open.
        opened: bool,
        current: Option<u32>,
        found: Vec<Candidate>,
    },
    Replay(Option<PublicationReplay>),
    PublicationReceipt(Publication),
    NotificationReplay(Option<(String, Vec<Author>, Option<String>)>),
    NotificationRound,
    RetryNotice(Delivery),
    Deliveries(Vec<Delivery>),
    DeliveredNoticeIds(Vec<String>),
    Linked {
        changed: bool,
        messages: Vec<PublishedMessage>,
    },
    Oversize,
    Cleanup,
}

pub(crate) enum Write {
    Create {
        thread: Option<String>,
        review_uid: Option<String>,
        round: u32,
        version: u32,
    },
    Edit {
        message: Message,
        thread_id: String,
        is_reply: bool,
        round: u32,
        version: u32,
    },
}

pub(crate) enum Effect {
    WriteInput,
    DiscardDraft,
    DeleteComment,
    SetStorage(keepdeck_discussions_api::StorageReport),
    Inspect,
    Append {
        write: Write,
        anchor: Option<Anchor>,
        key: String,
        body: String,
    },
    RecordDecision(keepdeck_discussions_api::Decision),
    Assign,
    LinkTask,
    Present(ReviewRound),
    Publish,
    ReportPublication {
        receipt: Publication,
        after: Option<String>,
    },
    EnqueueNotification,
    RetryNotification(Box<Delivery>),
    Notify(Box<Delivery>),
    Record(Box<Delivery>),
    Delete,
    Answer(Result<Reply, Failure>),
    Commit,
    Deliver,
}

pub(crate) fn update(state: &State, event: Event<'_>) -> Next<State, Effect> {
    match (state, event) {
        (State::New, Event::Begin(operation, subject)) => {
            let allowed = match (&subject, operation) {
                (Subject::User, Operation::Draft { .. } | Operation::Storage(_))
                | (Subject::Lifecycle, Operation::ForgetWorkspace { .. }) => true,
                (Subject::Agent { .. }, Operation::Draft { request, .. }) => !matches!(
                    request,
                    Request::Input(_)
                        | Request::Discussions { .. }
                        | Request::DiscussionsAt { .. }
                        | Request::DiscussionPlaces { .. }
                        | Request::OpenDiscussions { .. }
                        | Request::DiscussedReviews { .. }
                        | Request::Assign { .. }
                        | Request::Present {
                            confirmed: true,
                            ..
                        }
                        | Request::Notify { .. }
                        | Request::NotificationDeliveries { .. }
                        | Request::RetryNotification { .. }
                        | Request::NoticeThread { .. }
                        | Request::LinkTask { .. }
                ),
                _ => false,
            };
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
                Operation::Storage(request) => storage::decide(request, facts),
                Operation::Draft { request, .. } => decide(request, facts),
                Operation::ForgetWorkspace { .. } => Effect::Delete,
            };
            if matches!(effect, Effect::Notify(_)) {
                to(State::Notifying(subject.clone())).run(effect)
            } else {
                to(State::Prepared(subject.clone())).run(effect)
            }
        }
        (State::Notifying(subject), Event::Acknowledged(mut delivery, ack)) => {
            delivery.status = match ack {
                Ack::Accepted { notice_id } if notice_id == delivery.notice.id => {
                    DeliveryStatus::Delivered
                }
                _ => DeliveryStatus::Refused,
            };
            to(State::Prepared(subject.clone())).run(Effect::Record(delivery))
        }
        (State::Prepared(subject), Event::Commit(now, operation, growth)) if *subject == now => {
            if growth.is_some_and(|g| !g.allowed(operation)) {
                return stay().run(Effect::Answer(Err(Failure::QuotaExceeded)));
            }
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

fn valid_scope(of: &DiscussionScope) -> bool {
    match of {
        DiscussionScope::Branch(source) => pair::pair(source).is_some(),
        DiscussionScope::Unrecorded => true,
        DiscussionScope::Review(uid) => !uid.is_empty(),
    }
}

/// As many as a page holds.
const MAX_NAMED: usize = 16;

/// Each once, and no more of them than that.
fn valid_threads(threads: &[DiscussionAt]) -> bool {
    (1..=MAX_NAMED).contains(&threads.len())
        && threads
            .iter()
            .all(|thread| !thread.review_uid.is_empty() && thread.at > 0)
        && threads
            .iter()
            .collect::<std::collections::BTreeSet<_>>()
            .len()
            == threads.len()
}

fn valid_round(review: &ReviewRound) -> bool {
    !review.review_uid.is_empty() && review.number > 0
}

fn valid_notice_text(message: Option<&str>, recipients: &[Author]) -> bool {
    message.is_none_or(|text| !recipients.is_empty() && !text.trim().is_empty())
}

/// Operations that need the original checkout but no reproducible file. A
/// write among them is about what its round has recorded.
pub fn supports_stored_review(request: &Request) -> bool {
    matches!(
        request,
        Request::Input(_)
            | Request::PastDrafts { .. }
            | Request::DiscardDraft { .. }
            | Request::DeleteComment { .. }
            | Request::Deliveries { .. }
            | Request::Notify { .. }
            | Request::NotificationDeliveries { .. }
            | Request::RetryNotification { .. }
            | Request::Inbox
            | Request::MailInbox
            | Request::DeliveredNoticeIds
            | Request::Deliver { .. }
            | Request::Open { .. }
            | Request::NoticeThread { .. }
            | Request::LinkTask { .. }
            | Request::Reviews { .. }
            | Request::Discussions { .. }
            | Request::DiscussionsAt { .. }
            | Request::DiscussionPlaces { .. }
            | Request::OpenDiscussions { .. }
            | Request::DiscussedReviews { .. }
            | Request::RoundSource { .. }
            | Request::CurrentRoundSource { .. }
            | Request::Review { .. }
            | Request::Talk { .. }
            | Request::ReplyDraft { .. }
            | Request::Publish { .. }
            | Request::PublicationReceipt { .. }
            | Request::Assign {
                expected_epoch: Some(_),
                assignment_uuid: None,
                ..
            }
    ) || matches!(request, Request::Transition { action, .. } if thread::needs_no_code(action))
}

fn valid(operation: &Operation) -> bool {
    let (target, request) = match operation {
        Operation::Storage(request) => return storage::valid(request),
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
            Presentation::Unavailable,
        ) => !repository.is_empty() && !worktree.is_empty() && supports_stored_review(request),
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
            Request::Input(request) => {
                matches!(
                    (&resource.source, &target.presentation),
                    (Source::Git { .. }, Presentation::Unavailable)
                ) && input::valid(request)
            }
            Request::Transition {
                current,
                key,
                thread_id,
                action,
                ..
            } => {
                valid_round(current)
                    && !key.is_empty()
                    && !thread_id.is_empty()
                    && thread::valid(action)
            }
            Request::Assign {
                current,
                expected_epoch,
                assignment_uuid,
            } => {
                valid_round(current)
                    && matches!(
                        target.presentation,
                        Presentation::Git { .. } | Presentation::Unavailable
                    )
                    && (expected_epoch.is_some() || assignment_uuid.is_some())
            }
            Request::Present { current, key, .. } => valid_round(current) && !key.is_empty(),
            Request::PreviewRound { current, .. } | Request::RoundSource { current } => {
                valid_round(current)
            }
            Request::CurrentRoundSource { current } => {
                target.presentation == Presentation::Unavailable && valid_round(current)
            }
            Request::ReplyDraft {
                current,
                key,
                thread_id,
                ..
            } => valid_round(current) && !key.is_empty() && !thread_id.is_empty(),
            Request::Create {
                key,
                anchor,
                review,
                ..
            } => {
                review.as_ref().is_none_or(valid_round)
                    && !key.is_empty()
                    && anchor
                        .as_ref()
                        .is_none_or(|a| valid_anchor(a, &target.presentation))
            }
            Request::Edit { key, .. } => !key.is_empty(),
            Request::Read { version, .. } => version.is_none_or(|v| v > 0),
            Request::List { before } => before.is_none_or(|value| value > 0),
            Request::PastDrafts { review_uid, before } => {
                !review_uid.is_empty() && before.is_none_or(|value| value > 0)
            }
            Request::DiscardDraft {
                message,
                expected_version,
            } => {
                !message.review_uid.is_empty()
                    && !message.message_id.is_empty()
                    && *expected_version > 0
            }
            Request::DeleteComment { message } => {
                !message.review_uid.is_empty() && !message.message_id.is_empty()
            }
            Request::Notify {
                current,
                thread_id,
                recipients,
                key,
                message,
            } => {
                matches!(target.presentation, Presentation::Unavailable)
                    && valid_round(current)
                    // A question about one thread is for one agent.
                    && thread_id.as_ref().is_none_or(|id| !id.is_empty() && recipients.len() == 1)
                    && !key.is_empty()
                    && !recipients.is_empty()
                    && storage::bounded(request)
                    && recipients
                        .iter()
                        .all(|who| matches!(who, Author::Agent { .. }))
                    && valid_notice_text(message.as_deref(), recipients)
            }
            Request::NotificationDeliveries { notification_id } => {
                matches!(target.presentation, Presentation::Unavailable)
                    && !notification_id.is_empty()
            }
            Request::RetryNotification {
                notification_id,
                recipient,
            } => {
                matches!(target.presentation, Presentation::Unavailable)
                    && !notification_id.is_empty()
                    && matches!(recipient, Author::Agent { .. })
            }
            Request::Inbox | Request::MailInbox | Request::DeliveredNoticeIds => true,
            Request::Deliveries { publication_id } => !publication_id.is_empty(),
            Request::Deliver {
                publication_id,
                notice_id,
            } => !publication_id.is_empty() && !notice_id.is_empty(),
            Request::Open { link }
            | Request::NoticeThread { link, .. }
            | Request::LinkTask { link, .. } => {
                link.workspace == resource.workspace
                    && !link.review_uid.is_empty()
                    && !link.publication_id.is_empty()
                    && match request {
                        Request::NoticeThread {
                            thread_id, after, ..
                        } => !thread_id.is_empty() && *after >= 0,
                        Request::LinkTask {
                            thread_id,
                            task_uid,
                            ..
                        } => {
                            !thread_id.is_empty()
                                && !task_uid.is_empty()
                                && matches!(target.presentation, Presentation::Unavailable)
                        }
                        _ => true,
                    }
            }
            Request::Reviews { before } => before.is_none_or(|n| n > 0),
            Request::Discussions { of, page, .. } => {
                target.presentation == Presentation::Unavailable
                    && valid_scope(of)
                    && match page {
                        DiscussionPage::First => true,
                        DiscussionPage::After(place) | DiscussionPage::Before(place) => {
                            place.review > 0 && place.message >= 0
                        }
                    }
            }
            Request::DiscussionsAt { threads } => {
                target.presentation == Presentation::Unavailable && valid_threads(threads)
            }
            Request::DiscussionPlaces { of, since, after } => {
                target.presentation == Presentation::Unavailable
                    && !matches!(of, DiscussionScope::Review(_))
                    && valid_scope(of)
                    && since.is_none_or(|revision| revision >= 0)
                    && after.is_none_or(|place| place.review > 0 && place.message > 0)
            }
            Request::OpenDiscussions { of } => {
                target.presentation == Presentation::Unavailable && valid_scope(of)
            }
            Request::DiscussedReviews { of, after } => {
                target.presentation == Presentation::Unavailable
                    && valid_scope(of)
                    && after.is_none_or(|place| place.review > 0)
            }
            Request::Review { review_uid, page } => {
                !review_uid.is_empty() && thread::valid_page(page)
            }
            Request::Talk {
                review_uid, slice, ..
            } => {
                !review_uid.is_empty()
                    && match slice {
                        Slice::Publication { publication_id } => !publication_id.is_empty(),
                        Slice::Thread { thread_id } => !thread_id.is_empty(),
                        Slice::Since(_) => true,
                    }
            }
            Request::Published { review_uid } => !review_uid.is_empty(),
            Request::PublicationReceipt { review_uid, lookup } => {
                !review_uid.is_empty()
                    && match lookup {
                        PublicationLookup::Key(key) => !key.is_empty(),
                        PublicationLookup::Id { id, after } => {
                            !id.is_empty()
                                && after
                                    .as_deref()
                                    .is_none_or(|cursor| publication::after(id, cursor).is_some())
                        }
                    }
            }
            Request::Publish {
                review_uid,
                round,
                selected,
                key,
                recipients,
                message,
                ..
            } => {
                let mut ids = std::collections::BTreeSet::new();
                !review_uid.is_empty()
                    && *round > 0
                    && !key.is_empty()
                    && !selected.is_empty()
                    && valid_notice_text(message.as_deref(), recipients)
                    // Oversized legacy batches are compared to an existing
                    // receipt only. Never allocate a second unbounded set.
                    && (!storage::bounded(request) || selected.iter().all(|v| {
                        !v.message_id.is_empty() && v.version > 0 && ids.insert(&v.message_id)
                    }))
            }
        }
}

// The durable receipt is a sorted set. Never copy or sort untrusted input
// on a retry, including batches accepted before the current write limits.
fn same_members<T: Ord>(requested: &[T], saved: &[T]) -> bool {
    if requested.len() < saved.len() {
        return false;
    }
    let mut seen = vec![false; saved.len()];
    for item in requested {
        let Ok(at) = saved.binary_search(item) else {
            return false;
        };
        seen[at] = true;
    }
    seen.into_iter().all(|hit| hit)
}

fn decide(request: &Request, facts: Facts) -> Effect {
    if let Request::Input(request) = request {
        return input::decide(request, facts);
    }
    use Effect::Answer;
    if !matches!(facts, Facts::Previous { .. } | Facts::Replay(_)) && !storage::bounded(request) {
        return Answer(Err(Failure::Invalid));
    }
    match (request, facts) {
        (
            Request::Transition {
                current,
                thread_id,
                expected_version,
                action,
                ..
            },
            facts,
        ) => thread::decide(current, thread_id, *expected_version, action, facts),
        (Request::Reviews { .. }, Facts::Catalog(items, before)) => {
            Answer(Ok(Reply::Reviews { items, before }))
        }
        (Request::Discussions { .. }, Facts::Discussions(page)) => {
            Answer(Ok(Reply::Discussions(page)))
        }
        (Request::DiscussionsAt { .. }, Facts::DiscussionsAt(found)) => {
            Answer(Ok(Reply::DiscussionsAt(found)))
        }
        (Request::DiscussionPlaces { .. }, Facts::DiscussionPlaces(page)) => {
            Answer(Ok(Reply::DiscussionPlaces(page)))
        }
        (Request::DiscussedReviews { .. }, Facts::DiscussedReviews(page)) => {
            Answer(Ok(Reply::DiscussedReviews(page)))
        }
        (
            Request::Discussions { .. }
            | Request::DiscussionPlaces { .. }
            | Request::DiscussedReviews { .. },
            Facts::DiscussionsMoved,
        ) => Answer(Err(Failure::Conflict)),
        (Request::OpenDiscussions { .. }, Facts::OpenDiscussions(totals)) => {
            Answer(Ok(Reply::OpenDiscussions(totals)))
        }
        (Request::Review { .. }, Facts::History(review)) => Answer(Ok(Reply::Review(review))),
        (Request::Talk { .. }, Facts::Talk(talk)) => Answer(Ok(Reply::Talk(talk))),
        (
            Request::Assign {
                current,
                expected_epoch,
                ..
            },
            Facts::Assignment { latest, epoch },
        ) => {
            if current.number == latest && *expected_epoch == epoch {
                Effect::Assign
            } else {
                Answer(Err(Failure::Conflict))
            }
        }
        (
            Request::NoticeThread { .. },
            Facts::NoticeThread {
                task_uids,
                root,
                replies,
                next,
            },
        ) => Answer(Ok(Reply::NoticeThread {
            task_uids,
            root,
            replies,
            next,
        })),
        (Request::LinkTask { .. }, Facts::LinkedRoot) => Effect::LinkTask,
        (_, Facts::Missing | Facts::Discarded) => Answer(Err(Failure::Missing)),
        (Request::Present { current, .. }, Facts::Presented(receipt)) => {
            if let Some(number) =
                receipt.filter(|number| current.number.checked_add(1) == Some(*number))
            {
                Answer(Ok(Reply::Round(ReviewRound {
                    review_uid: current.review_uid.clone(),
                    number,
                })))
            } else {
                Answer(Err(Failure::Conflict))
            }
        }
        (Request::RoundSource { .. }, Facts::RoundSource(provenance)) => {
            Answer(Ok(Reply::RoundSource(provenance)))
        }
        (
            Request::CurrentRoundSource { current },
            Facts::CurrentRoundSource { latest, presentation, provenance },
        ) => {
            if latest != current.number {
                return Answer(Err(Failure::Conflict));
            }
            Answer(provenance.map(|provenance| Reply::CurrentRoundSource {
                presentation, provenance,
            }).ok_or(Failure::Missing))
        }
        (Request::PreviewRound { current, .. }, Facts::Presentation(candidate)) => {
            if candidate.latest != current.number {
                return Answer(Err(Failure::Conflict));
            }
            Answer(Ok(Reply::RoundPreview(Box::new(candidate.preview()))))
        }
        (
            Request::Present {
                current, confirmed, ..
            },
            Facts::Presentation(candidate),
        ) => {
            let latest = candidate.latest;
            if latest != current.number || latest == u32::MAX {
                return Answer(Err(Failure::Conflict));
            }
            match candidate.preview().change {
                RoundChange::Continue => {}
                RoundChange::BaseChanged
                | RoundChange::HistoryChanged
                | RoundChange::BaseAndHistoryChanged
                    if *confirmed => {}
                _ => return Answer(Err(Failure::Conflict)),
            }
            Effect::Present(ReviewRound {
                review_uid: current.review_uid.clone(),
                number: latest + 1,
            })
        }
        (
            Request::ReplyDraft {
                current,
                key,
                thread_id,
                body,
            },
            Facts::Root {
                round,
                same,
                anchor,
            },
        ) => {
            if round != current.number || !same {
                return Answer(Err(Failure::Conflict));
            }
            Effect::Append {
                write: Write::Create {
                    review_uid: Some(current.review_uid.clone()),
                    thread: Some(thread_id.clone()),
                    round,
                    version: 1,
                },
                anchor,
                key: key.clone(),
                body: body.clone(),
            }
        }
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
                    review,
                    body,
                    anchor,
                    ..
                } => {
                    !draft.is_reply
                        && draft.version == 1
                        && match (anchor, &draft.anchor) {
                            (Some(input), Some(recorded)) => input.matches_recorded(recorded),
                            (None, None) => true,
                            _ => false,
                        }
                        && *body == draft.body
                        && opened_review == review.is_none()
                        && review.as_ref().is_none_or(|r| {
                            r.review_uid == draft.message.review_uid && r.number == draft.round
                        })
                }
                Request::ReplyDraft {
                    current,
                    thread_id,
                    body,
                    ..
                } => {
                    draft.is_reply
                        && draft.version == 1
                        && *body == draft.body
                        && *thread_id == draft.thread_id
                        && current.number == draft.round
                        && current.review_uid == draft.message.review_uid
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
                review,
                key,
                body,
                anchor,
            },
            Facts::Review { round, git_source },
        ) => {
            let round = match (review, round) {
                (Some(expected), Some(round)) if expected.number == round => round,
                (Some(_), Some(_)) => return Answer(Err(Failure::Conflict)),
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
                    review_uid: review.as_ref().map(|r| r.review_uid.clone()),
                    thread: None,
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
            Facts::Message {
                draft: current,
                latest_round,
                published,
            },
        ) => {
            if published
                || current.round != latest_round
                || current.version != *expected_version
                || current.version == u32::MAX
            {
                return Answer(Err(Failure::Conflict));
            }
            let write = Write::Edit {
                message: current.message,
                thread_id: current.thread_id,
                is_reply: current.is_reply,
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
        (Request::Read { .. }, Facts::Message { draft, .. }) => Answer(Ok(Reply::Draft(draft))),
        (Request::List { .. } | Request::PastDrafts { .. }, Facts::List(items, before)) => {
            Answer(Ok(Reply::Drafts { items, before }))
        }
        (
            Request::DiscardDraft {
                expected_version, ..
            },
            Facts::Removal {
                version,
                discarded,
                published,
                editing,
            },
        ) => {
            if version != *expected_version || published || editing {
                Answer(Err(Failure::Conflict))
            } else if discarded {
                Answer(Ok(Reply::DraftDiscarded))
            } else {
                Effect::DiscardDraft
            }
        }
        // Only authorship counts. Deciding on a thread gives no right to its
        // texts.
        (Request::DeleteComment { .. }, Facts::Comment { own, deleted }) => {
            if !own {
                Answer(Err(Failure::Denied))
            } else if deleted {
                Answer(Ok(Reply::CommentDeleted))
            } else {
                Effect::DeleteComment
            }
        }
        (
            Request::Notify {
                recipients,
                message,
                ..
            },
            Facts::NotificationReplay(replay),
        ) => {
            let Some((id, original, saved_message)) = replay else {
                return Answer(Err(Failure::Conflict));
            };
            if message == &saved_message && same_members(recipients, &original) {
                Answer(Ok(Reply::Notification { id }))
            } else {
                Answer(Err(Failure::Conflict))
            }
        }
        (Request::Notify { .. }, Facts::NotificationRound) => Effect::EnqueueNotification,
        (Request::RetryNotification { .. }, Facts::RetryNotice(item)) => match item.status {
            DeliveryStatus::Pending | DeliveryStatus::Delivered => {
                Answer(Ok(Reply::NotificationDelivery {
                    id: item.notice.link.publication_id,
                    recipient: item.recipient,
                    status: item.status,
                }))
            }
            DeliveryStatus::Stopped | DeliveryStatus::Refused => {
                Effect::RetryNotification(Box::new(item))
            }
        },
        (
            Request::Inbox
            | Request::MailInbox
            | Request::Deliveries { .. }
            | Request::NotificationDeliveries { .. },
            Facts::Deliveries(rows),
        ) => Answer(Ok(Reply::Deliveries(rows))),
        (Request::DeliveredNoticeIds, Facts::DeliveredNoticeIds(ids)) => {
            Answer(Ok(Reply::DeliveredNoticeIds(ids)))
        }
        (Request::Deliver { notice_id, .. }, Facts::Deliveries(mut rows))
            if rows.len() == 1 && rows[0].notice.id == *notice_id =>
        {
            let item = rows.remove(0);
            if item.status == DeliveryStatus::Delivered
                || (item.notice.review_link_only && item.status == DeliveryStatus::Refused)
            {
                Answer(Ok(Reply::Delivery(item)))
            } else {
                Effect::Notify(Box::new(item))
            }
        }
        (Request::Open { .. }, Facts::Linked { changed, messages }) if !messages.is_empty() => {
            Answer(Ok(Reply::Linked { changed, messages }))
        }
        (_, Facts::Deliveries(_) | Facts::Linked { .. }) => Answer(Err(Failure::Missing)),
        (Request::PublicationReceipt { lookup, .. }, Facts::PublicationReceipt(receipt)) => {
            let after = match lookup {
                PublicationLookup::Key(_) => None,
                PublicationLookup::Id { after, .. } => after.clone(),
            };
            Effect::ReportPublication { receipt, after }
        }
        (
            Request::Publish {
                selected,
                recipients,
                message,
                ..
            },
            Facts::Replay(replay),
        ) => {
            let Some(saved) = replay else {
                return Answer(Err(Failure::Conflict));
            };
            // Revisions are unique. Repeating an addressee is harmless.
            if selected.len() == saved.selected.len()
                && same_members(selected, &saved.selected)
                && same_members(recipients, &saved.recipients)
                && message == &saved.message
            {
                Effect::ReportPublication {
                    receipt: saved.publication,
                    after: None,
                }
            } else {
                Answer(Err(Failure::Conflict))
            }
        }
        (
            Request::Publish {
                round, selected, ..
            },
            Facts::Selection {
                opened,
                current,
                found,
            },
        ) => {
            if found.len() != selected.len() {
                return Answer(Err(Failure::Missing));
            }
            // A comment on lines goes out only from the code it is about. A
            // reply adds no lines of its own.
            if !opened && found.iter().any(|row| !row.is_reply) {
                return Answer(Err(Failure::Invalid));
            }
            if current != Some(*round)
                || found.iter().zip(selected).any(|(row, expected)| {
                    row.published || row.editing || row.revision != *expected
                })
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
