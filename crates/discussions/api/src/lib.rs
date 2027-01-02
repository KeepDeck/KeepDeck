//! An operation names work, never its author. The owner checks the original
//! grant for this exact operation, including the current workspace instance.
pub mod anchor;
mod discussions;
mod input;
mod round;
mod talk;
use anchor::Anchor;
pub use discussions::*;
pub use input::*;
pub use round::*;
use serde::Serialize;
pub use talk::*;
use ts_rs::TS;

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

#[derive(Clone, Debug, PartialEq, Eq, Serialize, serde::Deserialize)]
pub enum Presentation {
    /// An authorized work with no open comparison.
    Unavailable,
    Git {
        snapshot: String,
    },
    Artifact {
        version: u32,
    },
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

#[derive(Clone, Debug, PartialEq, Eq, Serialize, serde::Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[ts(export, export_to = "discussionInputs/")]
pub struct Message {
    pub review_uid: String,
    pub message_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, serde::Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[ts(export, export_to = "discussionInputs/")]
pub struct ReviewRound {
    pub review_uid: String,
    pub number: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(
    tag = "kind",
    rename_all_fields = "camelCase",
    rename_all = "camelCase",
    deny_unknown_fields
)]
pub enum ThreadAction {
    Ready,
    Accept,
    Return {
        explanation: String,
    },
    /// Close an open thread without judging any fix.
    Resolve,
    Reopen,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Decision {
    pub current: ReviewRound,
    pub thread_id: String,
    pub version: u32,
    pub author: Author,
    pub action: ThreadAction,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(
    tag = "kind",
    rename_all_fields = "camelCase",
    rename_all = "camelCase",
    deny_unknown_fields
)]
pub enum ReviewPage {
    Threads {
        after: i64,
    },
    Replies {
        thread_id: String,
        after: i64,
    },
    /// The replies right before a place, or the last ones, still in order. The
    /// span says whether there are earlier ones, so no page follows it.
    EarlierReplies {
        thread_id: String,
        before: Option<i64>,
    },
    Decisions {
        thread_id: String,
        after: u32,
    },
    Rounds {
        after: u32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub enum ThreadStatus {
    Open,
    Ready,
    Closed,
}

/// What closed a thread: its author's resolution or an accepted fix.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Closure {
    Resolved,
    Accepted,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Thread {
    pub root: PublishedMessage,
    pub status: ThreadStatus,
    /// Present exactly while the thread is closed.
    pub closure: Option<Closure>,
    pub version: u32,
    pub can_mark_ready: bool,
    pub can_decide: bool,
    pub can_resolve: bool,
    pub can_reopen: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReviewItems {
    Threads(Vec<Thread>),
    Replies(Vec<PublishedMessage>),
    Decisions(Vec<Decision>),
    Rounds(Vec<(u32, Presentation)>),
}

/// A revoked assignment keeps its epoch so a stale request cannot restore it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Assignment {
    pub assignment_uuid: Option<String>,
    pub epoch: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Review {
    pub assignment: Option<Assignment>,
    pub number: u32,
    pub current: ReviewRound,
    pub presentation: Presentation,
    pub items: ReviewItems,
    /// Where a page of replies stands in its thread. None for no replies.
    pub span: Option<ReplySpan>,
    pub next: Option<ReviewPage>,
}

/// A page can be read on from either end: replies after `end`, or before
/// `start`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct ReplySpan {
    /// The number of its first reply in the thread, from 1.
    pub first: u32,
    pub start: i64,
    pub end: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReviewSummary {
    pub number: u32,
    pub current: ReviewRound,
    pub presentation: Presentation,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    /// Available only to the local author through its live Git checkout.
    Input(InputRequest),
    /// Public reviews for this work, newest number first.
    Reviews {
        before: Option<u32>,
    },
    /// Published threads of those reviews. Only for the local author, with no
    /// comparison open.
    Discussions {
        of: DiscussionScope,
        /// Leave out the closed ones.
        open_only: bool,
        page: DiscussionPage,
    },
    /// A few threads met before.
    DiscussionsAt {
        threads: Vec<DiscussionAt>,
    },
    /// Where all of them stand, with no text.
    DiscussionPlaces {
        of: DiscussionScope,
        /// Only what has changed since this state. None reads everything.
        since: Option<i64>,
        /// Where the page before ended.
        after: Option<DiscussionPlace>,
    },
    OpenDiscussions {
        of: DiscussionScope,
    },
    /// The reviews those threads are in, without reading a thread.
    DiscussedReviews {
        of: DiscussionScope,
        after: Option<DiscussedReviewPlace>,
    },
    /// Public history across snapshots of this authorized work.
    Review {
        review_uid: String,
        page: ReviewPage,
    },
    Assign {
        current: ReviewRound,
        expected_epoch: Option<String>,
        assignment_uuid: Option<String>,
    },
    Transition {
        current: ReviewRound,
        assignment_epoch: Option<String>,
        thread_id: String,
        expected_version: u32,
        action: ThreadAction,
        key: String,
    },
    /// Only the verified implementer can present a different snapshot.
    Present {
        current: ReviewRound,
        assignment_epoch: Option<String>,
        confirmed: bool,
        key: String,
    },
    PreviewRound {
        current: ReviewRound,
        assignment_epoch: Option<String>,
    },
    /// Read the exact Git inputs recorded for a public round in this checkout.
    RoundSource {
        current: ReviewRound,
    },
    /// The published current round and its recorded comparison for the selected checkout.
    CurrentRoundSource {
        current: ReviewRound,
    },
    ReplyDraft {
        current: ReviewRound,
        thread_id: String,
        key: String,
        body: String,
    },
    /// Published text and decisions, without an open comparison.
    Talk {
        review_uid: String,
        slice: Slice,
        after: Given,
        /// The mark of the first part, so that later parts end where it did.
        until: Option<Mark>,
        /// Stop after the row that fills so many bytes of text.
        room: usize,
    },
    /// None opens a parallel review. Some adds a separate private thread.
    Create {
        review: Option<ReviewRound>,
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
    List {
        before: Option<u32>,
    },
    /// This author's unpublished revisions from earlier rounds of a public review.
    PastDrafts {
        review_uid: String,
        before: Option<u32>,
    },
    DiscardDraft {
        message: Message,
        expected_version: u32,
    },
    /// Remove the text of the caller's own published comment for good. The
    /// thread, its replies and its decisions stay.
    DeleteComment {
        message: Message,
    },
    /// An unordered set of exact revisions from one presentation and round.
    Publish {
        review_uid: String,
        round: u32,
        selected: Vec<Revision>,
        /// A set of identities, never transient addresses or session IDs.
        recipients: Vec<Author>,
        key: String,
        /// Private text for the recipients of this publication.
        message: Option<String>,
    },
    /// The author's committed publication, even when its response was lost.
    PublicationReceipt {
        review_uid: String,
        lookup: PublicationLookup,
    },
    /// Notify exact recipients about an existing public round, or ask them
    /// about one published thread of it.
    Notify {
        current: ReviewRound,
        thread_id: Option<String>,
        recipients: Vec<Author>,
        key: String,
        message: Option<String>,
    },
    NotificationDeliveries {
        notification_id: String,
    },
    RetryNotification {
        notification_id: String,
        recipient: Author,
    },
    /// Public messages on the authorized presentation only.
    Published {
        review_uid: String,
    },
    /// Publisher's view of one batch.
    Deliveries {
        publication_id: String,
    },
    /// This recipient's links for the authorized work, across snapshots.
    Inbox,
    /// Links awaiting mail delivery and the recent delivered links.
    MailInbox,
    /// IDs of this recipient's delivered notices on the authorized work.
    DeliveredNoticeIds,
    /// A receipt applies only to this recipient's notice in this publication.
    Deliver {
        publication_id: String,
        notice_id: String,
    },
    Open {
        link: ReviewLink,
    },
    /// The host resolves the person's task against this workspace's board first.
    LinkTask {
        link: ReviewLink,
        thread_id: String,
        task_uid: String,
    },
    NoticeThread {
        link: ReviewLink,
        thread_id: String,
        after: i64,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Revision {
    pub message_id: String,
    pub version: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Publication {
    pub id: String,
    pub review_uid: String,
    pub round: u32,
    /// Permanent within the workspace.
    pub number: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PublicationLookup {
    Key(String),
    Id { id: String, after: Option<String> },
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct PublicationNotices {
    /// The status of the whole publication, at the time of its first page.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub counts: Option<DeliveryCounts>,
    pub items: Vec<DeliveryReceipt>,
    pub next: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct DeliveryCounts {
    pub pending: u64,
    pub stopped: u64,
    pub refused: u64,
    pub delivered: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DeliveryReceipt {
    pub recipient: Author,
    pub status: DeliveryStatus,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, serde::Deserialize)]
#[serde(
    tag = "kind",
    rename_all_fields = "camelCase",
    rename_all = "camelCase",
    deny_unknown_fields
)]
pub enum Author {
    User,
    Agent { assignment_uuid: String },
}

/// Internal KeepDeck navigation only. No path, text or capability.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReviewLink {
    pub workspace: String,
    pub review_uid: String,
    pub publication_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    /// Stable deduplication key, including after a lost acknowledgement.
    pub id: String,
    pub link: ReviewLink,
    pub number: u32,
    pub round: u32,
    pub review_link_only: bool,
    /// The only thread this link opens.
    pub thread_id: Option<String>,
    pub message: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum DeliveryStatus {
    Pending,
    Stopped,
    Refused,
    Delivered,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Delivery {
    pub notice: Notice,
    pub recipient: Author,
    pub status: DeliveryStatus,
    pub changed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PublishedMessage {
    pub publication_id: String,
    pub author: Author,
    /// Its author deleted it. The body is empty, the place and number remain.
    pub deleted: bool,
    pub revision: Draft,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Operation {
    Storage(StorageRequest),
    Draft {
        target: Box<Target>,
        request: Request,
    },
    /// Reserved for lifecycle cleanup through the trusted owner.
    ForgetWorkspace {
        workspace: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Draft {
    pub message: Message,
    pub thread_id: String,
    pub is_reply: bool,
    /// Original selection, shared by every revision of the thread.
    pub anchor: Option<Anchor>,
    pub round: u32,
    pub version: u32,
    pub body: String,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Reply {
    Input(InputAnswer),
    Assignment(Assignment),
    Reviews {
        items: Vec<ReviewSummary>,
        before: Option<u32>,
    },
    Discussions(Discussions),
    DiscussionsAt(DiscussionsAt),
    DiscussionPlaces(DiscussionPlaces),
    OpenDiscussions(DiscussionTotals),
    DiscussedReviews(DiscussedReviews),
    Review(Review),
    Talk(Talk),
    Storage(StorageReport),
    Decision(Decision),
    Round(ReviewRound),
    RoundPreview(Box<RoundPreview>),
    RoundSource(Option<GitProvenance>),
    CurrentRoundSource {
        presentation: Presentation,
        provenance: GitProvenance,
    },
    Draft(Draft),
    Drafts {
        items: Vec<Draft>,
        before: Option<u32>,
    },
    DraftDiscarded,
    CommentDeleted,
    Publication {
        receipt: Publication,
        notices: PublicationNotices,
    },
    Notification {
        id: String,
    },
    NotificationDelivery {
        id: String,
        recipient: Author,
        status: DeliveryStatus,
    },
    Published {
        number: u32,
        messages: Vec<PublishedMessage>,
    },
    Deliveries(Vec<Delivery>),
    DeliveredNoticeIds(Vec<String>),
    Delivery(Delivery),
    Linked {
        changed: bool,
        messages: Vec<PublishedMessage>,
    },
    TaskLinked,
    NoticeThread {
        task_uids: Vec<String>,
        root: Box<PublishedMessage>,
        replies: Vec<PublishedMessage>,
        next: Option<i64>,
    },
    Forgotten,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum StorageRequest {
    Read,
    Set { version: u32, limits: StorageLimits },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum StorageLevel {
    Normal,
    Warning,
    Reserved,
    Full,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Budget {
    pub used: u64,
    pub level: StorageLevel,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct WorkspaceUsage {
    pub workspace: String,
    pub budget: Budget,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageReport {
    pub version: u32,
    pub limits: StorageLimits,
    pub warning_percent: u64,
    pub reserve_percent: u64,
    pub profile: Budget,
    pub workspaces: Vec<WorkspaceUsage>,
    pub database_bytes: u64,
    pub free_pages: u64,
    pub page_bytes: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StorageLimits {
    pub workspace_mib: u32,
    pub profile_mib: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Failure {
    QuotaExceeded,
    Denied,
    Invalid,
    Missing,
    Conflict,
    Unavailable,
}
