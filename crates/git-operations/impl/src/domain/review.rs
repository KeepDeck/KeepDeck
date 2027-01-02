//! Public inputs identify a visible span, never a stored anchor or actor.
//! Resolve spans against the same snapshot used to authorize the operation.
use super::{
    anchor::Position,
    wire::{GitHistoryBase, GitName},
};
use keepdeck_discussions_api::{
    anchor::{Anchor, Side},
    *,
};
use serde::{Deserialize, Serialize};
use std::ops::Range;

#[derive(Deserialize, Serialize, Clone, Copy)]
#[serde(rename_all = "camelCase")]
pub enum Pane {
    Before,
    After,
}

impl From<Pane> for Side {
    fn from(side: Pane) -> Side {
        match side {
            Pane::Before => Side::Before,
            Pane::After => Side::After,
        }
    }
}

#[derive(Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum Action {
    List {
        before: Option<u32>,
    },
    PastDrafts {
        review_uid: String,
        before: Option<u32>,
    },
    DiscardDraft {
        message: Message,
        expected_version: u32,
    },
    /// The user's own published comment.
    DeleteComment {
        message: Message,
    },
    Reviews {
        before: Option<u32>,
    },
    /// Published threads of this checkout's reviews.
    Discussions {
        of: Reviews,
        #[serde(default)]
        open_only: bool,
        from: Option<Beside>,
    },
    /// A few of them in full, each by its place.
    DiscussionsAt {
        threads: Vec<DiscussionAt>,
    },
    /// Where they stand, all or those changed since a state.
    DiscussionPlaces {
        of: Reviews,
        #[serde(default)]
        since: Option<i64>,
        #[serde(default)]
        after: Option<DiscussionPlace>,
    },
    OpenDiscussions {
        of: Reviews,
    },
    /// The reviews themselves, for choosing one of them.
    DiscussedReviews {
        of: Reviews,
        after: Option<DiscussedReviewPlace>,
    },
    Review {
        review_uid: String,
        page: ReviewPage,
    },
    Create {
        review: Option<ReviewRound>,
        side: Pane,
        first: u32,
        end: u32,
        body: String,
        key: String,
    },
    Edit {
        message: Message,
        expected_version: u32,
        body: String,
        key: String,
    },
    ReplyDraft {
        current: ReviewRound,
        thread_id: String,
        body: String,
        key: String,
    },
    Assign {
        current: ReviewRound,
        expected_epoch: Option<String>,
        assignment_uuid: Option<String>,
    },
    Present {
        current: ReviewRound,
        assignment_epoch: Option<String>,
        key: String,
    },
    PreviewRound {
        current: ReviewRound,
    },
    ConfirmRound {
        current: ReviewRound,
        key: String,
    },
    Transition {
        current: ReviewRound,
        assignment_epoch: Option<String>,
        thread_id: String,
        expected_version: u32,
        action: ThreadAction,
        key: String,
    },
    Publish {
        review_uid: String,
        round: u32,
        selected: Vec<Revision>,
        recipients: Vec<Author>,
        key: String,
        notification_message: Option<String>,
    },
    Deliveries {
        publication_id: String,
    },
    Notify {
        current: ReviewRound,
        thread_id: Option<String>,
        recipients: Vec<Author>,
        key: String,
        notification_message: Option<String>,
    },
    NotificationDeliveries {
        notification_id: String,
    },
    RetryNotification {
        notification_id: String,
        recipient: Author,
    },
}

/// Whose threads the page asks for. A filter, not evidence: the commits need
/// not exist, and the reader's rights come from the checkout alone.
#[derive(Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum Reviews {
    Branch {
        head: String,
        /// None with a detached HEAD.
        branch: Option<GitName>,
        base: GitHistoryBase,
    },
    Unrecorded,
    Review {
        review_uid: String,
    },
}

/// The side of a known thread to read on.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Beside {
    After(DiscussionPlace),
    Before(DiscussionPlace),
}

impl From<Reviews> for DiscussionScope {
    fn from(of: Reviews) -> Self {
        match of {
            Reviews::Branch { head, branch, base } => Self::Branch(Box::new(GitProvenance {
                kind: GitComparisonKind::Branch,
                before: None,
                after: Some(head),
                base: Some(base.into()),
                branch: branch.map(|name| name.bytes().to_vec()),
            })),
            Reviews::Unrecorded => Self::Unrecorded,
            Reviews::Review { review_uid } => Self::Review(review_uid),
        }
    }
}

/// Convert the caller's command before any I/O. Only the quotation itself
/// needs the original, verified snapshot. The transport can inspect the
/// command's credentials even if that file is no longer available.
pub struct ReviewRequest {
    request: Request,
    span: Option<(Side, Range<u32>)>,
}

impl ReviewRequest {
    pub fn operation(&self) -> &Request {
        &self.request
    }

    pub fn bound_to_recorded_round(&self, round: &ReviewRound) -> Result<(), Failure> {
        match &self.request {
            Request::Review {
                review_uid,
                page: ReviewPage::Threads { .. } | ReviewPage::Replies { .. } | ReviewPage::Decisions { .. },
            } if *review_uid == round.review_uid => Ok(()),
            Request::Transition {
                current,
                assignment_epoch: None,
                action: ThreadAction::Accept | ThreadAction::Return { .. } | ThreadAction::Reopen,
                ..
            } if current == round => Ok(()),
            _ => Err(Failure::Denied),
        }
    }

    pub(crate) fn resolve(
        mut self,
        expected: Option<&str>,
        snapshot: &str,
        capture: impl FnOnce(Side, Range<u32>) -> Result<Anchor, Failure>,
    ) -> Result<Request, Failure> {
        if !match expected {
            Some(id) => id == snapshot,
            None => matches!(
                self.request,
                Request::List { before: None } | Request::Reviews { .. }
            ),
        } {
            return Err(Failure::Conflict);
        }
        if let Request::Create { anchor, .. } = &mut self.request {
            let (side, lines) = self.span.ok_or(Failure::Invalid)?;
            *anchor = Some(capture(side, lines)?);
        }
        Ok(self.request)
    }
}

impl Action {
    pub fn is_notification(&self) -> bool {
        matches!(
            self,
            Self::Notify { .. }
                | Self::NotificationDeliveries { .. }
                | Self::RetryNotification { .. }
        )
    }

    /// Finding them walks every pane. Reading published text, with no
    /// comparison to publish from, needs none.
    pub fn needs_recipients(&self, comparing: bool) -> bool {
        let reads = matches!(
            self,
            Self::Discussions { .. }
                | Self::DiscussionsAt { .. }
                | Self::DiscussionPlaces { .. }
                | Self::OpenDiscussions { .. }
                | Self::DiscussedReviews { .. }
                | Self::Review {
                    page: ReviewPage::Replies { .. } | ReviewPage::EarlierReplies { .. },
                    ..
                }
        );
        !self.is_notification() && (comparing || !reads)
    }

    /// The checkout route exposes the catalog, published threads and their
    /// replies, revocation, stored drafts and the removal of a comment. It
    /// reads no code.
    pub fn for_checkout(self) -> Result<Request, Failure> {
        match self.prepare().request {
            request @ (Request::Reviews { .. }
            | Request::Discussions { .. }
            | Request::DiscussionsAt { .. }
            | Request::DiscussionPlaces { .. }
            | Request::OpenDiscussions { .. }
            | Request::DiscussedReviews { .. }
            | Request::PastDrafts { .. }
            | Request::DiscardDraft { .. }
            | Request::DeleteComment { .. }
            | Request::Notify { .. }
            | Request::NotificationDeliveries { .. }
            | Request::RetryNotification { .. }
            | Request::Review {
                page:
                    ReviewPage::Rounds { after: 0 }
                    | ReviewPage::Replies { .. }
                    | ReviewPage::EarlierReplies { .. },
                ..
            }
            | Request::Assign {
                expected_epoch: Some(_),
                assignment_uuid: None,
                ..
            }) => Ok(request),
            _ => Err(Failure::Denied),
        }
    }

    pub fn prepare(self) -> ReviewRequest {
        let mut span = None;
        let request = match self {
            Self::List { before } => Request::List { before },
            Self::PastDrafts { review_uid, before } => Request::PastDrafts { review_uid, before },
            Self::DiscardDraft {
                message,
                expected_version,
            } => Request::DiscardDraft {
                message,
                expected_version,
            },
            Self::DeleteComment { message } => Request::DeleteComment { message },
            Self::Reviews { before } => Request::Reviews { before },
            Self::Discussions {
                of,
                open_only,
                from,
            } => Request::Discussions {
                of: of.into(),
                open_only,
                page: match from {
                    None => DiscussionPage::First,
                    Some(Beside::After(place)) => DiscussionPage::After(place),
                    Some(Beside::Before(place)) => DiscussionPage::Before(place),
                },
            },
            Self::DiscussionsAt { threads } => Request::DiscussionsAt { threads },
            Self::DiscussionPlaces { of, since, after } => Request::DiscussionPlaces {
                of: of.into(),
                since,
                after,
            },
            Self::OpenDiscussions { of } => Request::OpenDiscussions { of: of.into() },
            Self::DiscussedReviews { of, after } => Request::DiscussedReviews {
                of: of.into(),
                after,
            },
            Self::Review { review_uid, page } => Request::Review { review_uid, page },
            Self::Create {
                review,
                side,
                first,
                end,
                body,
                key,
            } => {
                span = Some((side.into(), first..end));
                Request::Create {
                    review,
                    anchor: None,
                    body,
                    key,
                }
            }
            Self::Edit {
                message,
                expected_version,
                body,
                key,
            } => Request::Edit {
                message,
                expected_version,
                body,
                key,
            },
            Self::ReplyDraft {
                current,
                thread_id,
                body,
                key,
            } => Request::ReplyDraft {
                current,
                thread_id,
                body,
                key,
            },
            Self::Assign {
                current,
                expected_epoch,
                assignment_uuid,
            } => Request::Assign {
                current,
                expected_epoch,
                assignment_uuid,
            },
            Self::Present {
                current,
                key,
                assignment_epoch,
            } => Request::Present {
                current,
                key,
                assignment_epoch,
                confirmed: false,
            },
            Self::PreviewRound { current } => Request::PreviewRound {
                current,
                assignment_epoch: None,
            },
            Self::ConfirmRound { current, key } => Request::Present {
                current,
                key,
                assignment_epoch: None,
                confirmed: true,
            },
            Self::Transition {
                current,
                assignment_epoch,
                thread_id,
                expected_version,
                action,
                key,
            } => Request::Transition {
                current,
                assignment_epoch,
                thread_id,
                expected_version,
                action,
                key,
            },
            Self::Publish {
                review_uid,
                round,
                selected,
                recipients,
                key,
                notification_message,
            } => Request::Publish {
                review_uid,
                round,
                selected,
                recipients,
                key,
                message: notification_message,
            },
            Self::Deliveries { publication_id } => Request::Deliveries { publication_id },
            Self::Notify {
                current,
                thread_id,
                recipients,
                key,
                notification_message,
            } => Request::Notify {
                current,
                thread_id,
                recipients,
                key,
                message: notification_message,
            },
            Self::NotificationDeliveries { notification_id } => {
                Request::NotificationDeliveries { notification_id }
            }
            Self::RetryNotification {
                notification_id,
                recipient,
            } => Request::RetryNotification {
                notification_id,
                recipient,
            },
        };
        ReviewRequest { request, span }
    }
}

#[derive(Serialize)]
pub struct Answer {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub snapshot: Option<String>,
    result: Output,
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum Output {
    Drafts {
        items: Vec<Comment>,
        before: Option<u32>,
    },
    Draft {
        draft: Comment,
    },
    DraftDiscarded,
    CommentDeleted,
    Reviews {
        items: Vec<Summary>,
        before: Option<u32>,
    },
    Discussions {
        open: u32,
        revision: i64,
        reviews: Vec<Discussed>,
        items: Vec<Listed>,
        next: Option<DiscussionPlace>,
    },
    DiscussionsAt {
        reviews: Vec<Discussed>,
        items: Vec<Whole>,
    },
    DiscussionPlaces {
        open: u32,
        revision: i64,
        left: Vec<u32>,
        items: Vec<Placed>,
        next: Option<DiscussionPlace>,
    },
    OpenDiscussions {
        open: u32,
        revision: i64,
    },
    DiscussedReviews {
        open: u32,
        revision: i64,
        items: Vec<Discussed>,
        next: Option<DiscussedReviewPlace>,
    },
    Assignment {
        assignment: Assignment,
    },
    Review {
        assignment: Option<Assignment>,
        review: Summary,
        items: Page,
        #[serde(skip_serializing_if = "Option::is_none")]
        span: Option<ReplySpan>,
        next: Option<ReviewPage>,
    },
    Publication {
        publication: Publication,
    },
    Notification {
        id: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        delivery: Option<DeliveryReceipt>,
    },
    Decision {
        decision: Decision,
    },
    Round {
        current: ReviewRound,
    },
    RoundPreview {
        preview: Box<RoundPreview>,
    },
    Deliveries {
        items: Vec<DeliveryReceipt>,
    },
}

#[derive(Serialize)]
struct Summary {
    number: u32,
    current: ReviewRound,
    snapshot: String,
}

/// A review in a list of discussions, and what its latest round compares.
#[derive(Serialize)]
struct Discussed {
    #[serde(flatten)]
    review: Summary,
    author: Author,
    assignment: Option<Assignment>,
    open: u32,
    provenance: Option<GitProvenance>,
}

/// What a list shows of a thread, without its comment and quotation.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Listed {
    review_uid: String,
    thread_id: String,
    at: i64,
    author: Author,
    round: u32,
    status: ThreadStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    closure: Option<Closure>,
    version: u32,
    replies: u32,
    last_reply: u32,
    /// The comparison the thread was started on, not the review's latest.
    snapshot: String,
    span: Option<Lines>,
    deleted: bool,
    preview: String,
    cut: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Placed {
    review_uid: String,
    number: u32,
    /// As in `Listed`.
    snapshot: String,
    threads: Vec<PlacedAt>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PlacedAt {
    thread_id: String,
    at: i64,
    open: bool,
    span: Lines,
}

impl From<DiscussionSpan> for Lines {
    fn from(span: DiscussionSpan) -> Self {
        Self {
            path: span.path.into(),
            side: match span.side {
                Side::Before => Pane::Before,
                Side::After => Pane::After,
            },
            lines: span.lines,
        }
    }
}

#[derive(Serialize)]
struct Lines {
    path: GitName,
    side: Pane,
    lines: Range<u32>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Whole {
    thread: Discussion,
    at: i64,
    replies: u32,
    last_reply: u32,
    /// As in `Listed`.
    snapshot: String,
}

#[derive(Serialize)]
#[serde(tag = "kind", content = "rows", rename_all = "camelCase")]
enum Page {
    Threads(Vec<Discussion>),
    Replies(Vec<Post>),
    Decisions(Vec<Decision>),
    Rounds(Vec<(u32, String)>),
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Discussion {
    root: Post,
    status: ThreadStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    closure: Option<Closure>,
    version: u32,
    can_mark_ready: bool,
    can_decide: bool,
    can_resolve: bool,
    can_reopen: bool,
}

#[derive(Serialize)]
struct Post {
    #[serde(rename = "publicationId", skip_serializing_if = "Option::is_none")]
    publication_id: Option<String>,
    author: Author,
    /// Its author deleted it, and the body is empty.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    deleted: bool,
    revision: Comment,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Comment {
    message: Message,
    thread_id: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    is_reply: bool,
    round: u32,
    version: u32,
    body: String,
    anchor: Option<Span>,
}

#[derive(Serialize)]
struct Span {
    path: GitName,
    side: Pane,
    lines: Range<u32>,
    quote: String,
    position: Position,
}

fn git(p: Presentation) -> Result<String, Failure> {
    match p {
        Presentation::Git { snapshot } => Ok(snapshot),
        _ => Err(Failure::Unavailable),
    }
}

impl Answer {
    pub fn for_checkout(reply: Reply) -> Result<Self, Failure> {
        if !matches!(
            &reply,
            Reply::Reviews { .. }
                | Reply::Discussions(_)
                | Reply::DiscussionsAt(_)
                | Reply::DiscussionPlaces(_)
                | Reply::OpenDiscussions { .. }
                | Reply::DiscussedReviews(_)
                | Reply::Drafts { .. }
                | Reply::DraftDiscarded
                | Reply::CommentDeleted
                | Reply::Notification { .. }
                | Reply::NotificationDelivery { .. }
                | Reply::Deliveries(_)
                | Reply::Review(Review {
                    items: ReviewItems::Rounds(_) | ReviewItems::Replies(_),
                    ..
                })
                | Reply::Assignment(Assignment {
                    assignment_uuid: None,
                    ..
                })
        ) {
            return Err(Failure::Invalid);
        }
        Self::project(None, reply, &Author::User, |_, _| Position::Unavailable)
    }

    pub(crate) fn project(
        snapshot: Option<String>,
        reply: Reply,
        reader: &Author,
        locate: impl Fn(&Anchor, Side) -> Position,
    ) -> Result<Self, Failure> {
        let comment = |d: Draft| -> Result<Comment, Failure> {
            let anchor = match d.anchor.as_ref() {
                None => None,
                Some(original @ Anchor::GitV1(a)) => {
                    let (side, file) = match a.side {
                        Side::Before => (Pane::Before, a.before.as_ref()),
                        Side::After => (Pane::After, a.after.as_ref()),
                    };
                    let path = file.ok_or(Failure::Unavailable)?.path.clone().into();
                    Some(Span {
                        path,
                        side,
                        lines: a.lines.clone(),
                        quote: a.excerpt.quote.clone(),
                        position: locate(original, a.side),
                    })
                }
                Some(_) => return Err(Failure::Unavailable),
            };
            Ok(Comment {
                message: d.message,
                thread_id: d.thread_id,
                is_reply: d.is_reply,
                round: d.round,
                version: d.version,
                body: d.body,
                anchor,
            })
        };
        let post = |p: PublishedMessage| -> Result<Post, Failure> {
            Ok(Post {
                publication_id: (&p.author == reader).then_some(p.publication_id),
                author: p.author,
                deleted: p.deleted,
                revision: comment(p.revision)?,
            })
        };
        let summary = |review: ReviewSummary| -> Result<Summary, Failure> {
            Ok(Summary {
                number: review.number,
                current: review.current,
                snapshot: git(review.presentation)?,
            })
        };
        let discussed = |r: DiscussedReview| -> Result<Discussed, Failure> {
            Ok(Discussed {
                review: summary(r.review)?,
                author: r.author,
                assignment: r.assignment,
                open: r.open,
                provenance: r.provenance,
            })
        };
        let discussion = |t: Thread| -> Result<Discussion, Failure> {
            Ok(Discussion {
                root: post(t.root)?,
                status: t.status,
                closure: t.closure,
                version: t.version,
                can_mark_ready: t.can_mark_ready,
                can_decide: t.can_decide,
                can_resolve: t.can_resolve,
                can_reopen: t.can_reopen,
            })
        };
        let result = match reply {
            Reply::Draft(d) => Output::Draft { draft: comment(d)? },
            Reply::DraftDiscarded => Output::DraftDiscarded,
            Reply::CommentDeleted => Output::CommentDeleted,
            Reply::Drafts { items, before } => Output::Drafts {
                items: items.into_iter().map(comment).collect::<Result<_, _>>()?,
                before,
            },
            Reply::Reviews { items, before } => Output::Reviews {
                items: items.into_iter().map(summary).collect::<Result<_, _>>()?,
                before,
            },
            Reply::Discussions(page) => Output::Discussions {
                open: page.totals.open,
                revision: page.totals.revision,
                reviews: page
                    .reviews
                    .into_iter()
                    .map(discussed)
                    .collect::<Result<_, _>>()?,
                items: page
                    .threads
                    .into_iter()
                    .map(|t| {
                        Ok(Listed {
                            review_uid: t.review_uid,
                            thread_id: t.thread_id,
                            at: t.at,
                            author: t.author,
                            round: t.round,
                            status: t.status,
                            closure: t.closure,
                            version: t.version,
                            replies: t.replies,
                            last_reply: t.last_reply,
                            snapshot: git(t.presentation)?,
                            span: t.span.map(Lines::from),
                            deleted: t.deleted,
                            preview: t.preview,
                            cut: t.cut,
                        })
                    })
                    .collect::<Result<_, Failure>>()?,
                next: page.next,
            },
            Reply::DiscussionsAt(found) => Output::DiscussionsAt {
                reviews: found
                    .reviews
                    .into_iter()
                    .map(discussed)
                    .collect::<Result<_, _>>()?,
                items: found
                    .threads
                    .into_iter()
                    .map(|t| {
                        Ok(Whole {
                            thread: discussion(t.thread)?,
                            at: t.at,
                            replies: t.replies,
                            last_reply: t.last_reply,
                            snapshot: git(t.presentation)?,
                        })
                    })
                    .collect::<Result<_, Failure>>()?,
            },
            Reply::DiscussionPlaces(page) => Output::DiscussionPlaces {
                open: page.totals.open,
                revision: page.totals.revision,
                left: page.left,
                items: page
                    .reviews
                    .into_iter()
                    .map(|review| {
                        Ok(Placed {
                            review_uid: review.review_uid,
                            number: review.number,
                            snapshot: git(review.presentation)?,
                            threads: review
                                .threads
                                .into_iter()
                                .map(|thread| PlacedAt {
                                    thread_id: thread.thread_id,
                                    at: thread.at,
                                    open: thread.open,
                                    span: thread.span.into(),
                                })
                                .collect(),
                        })
                    })
                    .collect::<Result<_, Failure>>()?,
                next: page.next,
            },
            Reply::OpenDiscussions(totals) => Output::OpenDiscussions {
                open: totals.open,
                revision: totals.revision,
            },
            Reply::DiscussedReviews(page) => Output::DiscussedReviews {
                open: page.totals.open,
                revision: page.totals.revision,
                items: page
                    .reviews
                    .into_iter()
                    .map(discussed)
                    .collect::<Result<_, _>>()?,
                next: page.next,
            },
            Reply::Assignment(assignment) => Output::Assignment { assignment },
            Reply::Review(r) => Output::Review {
                assignment: r.assignment,
                review: Summary {
                    number: r.number,
                    current: r.current,
                    snapshot: git(r.presentation)?,
                },
                span: r.span,
                next: r.next,
                items: match r.items {
                    ReviewItems::Threads(rows) => {
                        Page::Threads(rows.into_iter().map(discussion).collect::<Result<_, _>>()?)
                    }
                    ReviewItems::Replies(rows) => {
                        Page::Replies(rows.into_iter().map(post).collect::<Result<_, _>>()?)
                    }
                    ReviewItems::Decisions(rows) => Page::Decisions(rows),
                    ReviewItems::Rounds(rows) => Page::Rounds(
                        rows.into_iter()
                            .map(|(n, p)| Ok((n, git(p)?)))
                            .collect::<Result<_, Failure>>()?,
                    ),
                },
            },
            Reply::Publication { receipt, .. } => Output::Publication {
                publication: receipt,
            },
            Reply::Notification { id } => Output::Notification { id, delivery: None },
            Reply::NotificationDelivery {
                id,
                recipient,
                status,
            } => Output::Notification {
                id,
                delivery: Some(DeliveryReceipt { recipient, status }),
            },
            Reply::Decision(decision) => Output::Decision { decision },
            Reply::Round(current) => Output::Round { current },
            Reply::RoundPreview(preview) => Output::RoundPreview { preview },
            Reply::Deliveries(rows) => Output::Deliveries {
                items: rows
                    .into_iter()
                    .map(|d| DeliveryReceipt {
                        recipient: d.recipient,
                        status: d.status,
                    })
                    .collect(),
            },
            _ => return Err(Failure::Invalid),
        };
        Ok(Self { snapshot, result })
    }
}
