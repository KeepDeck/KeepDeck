use super::{Effect, Facts};
use keepdeck_discussions_api::{
    Author, Closure, Decision, Failure, PublishedMessage, Reply, ReviewPage, ReviewRound, Source,
    Thread, ThreadAction, ThreadStatus,
};

pub(crate) fn valid_page(page: &ReviewPage) -> bool {
    match page {
        ReviewPage::Threads { after } => *after >= 0,
        ReviewPage::Replies { thread_id, after } => !thread_id.is_empty() && *after >= 0,
        ReviewPage::EarlierReplies { thread_id, before } => {
            !thread_id.is_empty() && before.is_none_or(|place| place > 0)
        }
        ReviewPage::Decisions { thread_id, .. } => !thread_id.is_empty(),
        ReviewPage::Rounds { .. } => true,
    }
}

/// What the last decision left of a thread, whichever round its review comes
/// to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Standing {
    pub closure: Option<Closure>,
    /// The round whose code is said to answer it.
    pub ready: Option<u32>,
}

impl Standing {
    pub(crate) fn of(last: &Decision) -> Self {
        let (closure, ready) = match last.action {
            ThreadAction::Accept => (Some(Closure::Accepted), None),
            ThreadAction::Resolve => (Some(Closure::Resolved), None),
            ThreadAction::Ready => (None, Some(last.current.number)),
            ThreadAction::Return { .. } | ThreadAction::Reopen => (None, None),
        };
        Self { closure, ready }
    }

    pub(crate) fn status(self, round: u32) -> ThreadStatus {
        if self.closure.is_some() {
            ThreadStatus::Closed
        } else if self.ready == Some(round) {
            ThreadStatus::Ready
        } else {
            ThreadStatus::Open
        }
    }
}

pub(crate) fn closure(last: &Decision) -> Option<Closure> {
    Standing::of(last).closure
}

pub(crate) fn status(previous: Option<&Decision>, current: &ReviewRound) -> ThreadStatus {
    previous
        .map(Standing::of)
        .unwrap_or_default()
        .status(current.number)
}

/// Where a comment begins, for a list of them, and whether it goes on.
pub(crate) fn preview(body: &str) -> (&str, bool) {
    let text = body.trim_start();
    let mut end = text.len().min(512);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    (&text[..end], end < text.len())
}

/// Where a step starts from. What a reader is offered and what is accepted
/// both ask here.
fn starts_from(action: &ThreadAction) -> ThreadStatus {
    match action {
        ThreadAction::Ready | ThreadAction::Resolve => ThreadStatus::Open,
        ThreadAction::Accept | ThreadAction::Return { .. } => ThreadStatus::Ready,
        ThreadAction::Reopen => ThreadStatus::Closed,
    }
}

/// These steps say nothing about the code, so none has to be open for them.
pub(super) fn needs_no_code(action: &ThreadAction) -> bool {
    matches!(action, ThreadAction::Resolve | ThreadAction::Reopen)
}

pub(crate) enum Role {
    Author,
    UserOnAgentThread,
    Reader,
}

impl Role {
    pub(crate) fn for_thread(
        source: &Source,
        actor: &Author,
        root: &Author,
        owns_root: bool,
    ) -> Self {
        if owns_root {
            Self::Author
        } else if matches!(
            (source, actor, root),
            (Source::Git { .. }, Author::User, Author::Agent { .. })
        ) {
            Self::UserOnAgentThread
        } else {
            Self::Reader
        }
    }

    fn allows(&self, action: &ThreadAction) -> bool {
        match action {
            // The assignment gate checks Ready independently of authorship.
            ThreadAction::Ready => true,
            ThreadAction::Accept | ThreadAction::Return { .. } | ThreadAction::Reopen => {
                matches!(self, Self::Author | Self::UserOnAgentThread)
            }
            ThreadAction::Resolve => matches!(self, Self::Author),
        }
    }
}

pub(crate) fn describe(
    root: PublishedMessage,
    current: &ReviewRound,
    last: Option<Decision>,
    role: Role,
    presenter: bool,
) -> Thread {
    let status = status(last.as_ref(), current);
    let allows = |action| role.allows(&action) && starts_from(&action) == status;
    Thread {
        root,
        status,
        closure: last.as_ref().and_then(closure),
        version: last.map_or(0, |d| d.version),
        can_mark_ready: presenter && allows(ThreadAction::Ready),
        can_decide: allows(ThreadAction::Accept),
        can_resolve: allows(ThreadAction::Resolve),
        can_reopen: allows(ThreadAction::Reopen),
    }
}

pub(crate) struct Current {
    pub actor: Author,
    pub role: Role,
    pub round: u32,
    pub last: Option<Decision>,
}

pub(super) fn valid(action: &ThreadAction) -> bool {
    !matches!(action,ThreadAction::Return{explanation} if explanation.trim().is_empty())
}

pub(super) fn decide(
    current: &ReviewRound,
    thread_id: &str,
    expected: u32,
    action: &ThreadAction,
    facts: Facts,
) -> Effect {
    use Effect::Answer;
    let thread = match facts {
        Facts::Recorded(saved) => {
            return Answer(match saved {
                Some(d)
                    if d.current == *current
                        && d.thread_id == thread_id
                        && d.action == *action
                        && expected.checked_add(1) == Some(d.version) =>
                {
                    Ok(Reply::Decision(d))
                }
                _ => Err(Failure::Conflict),
            })
        }
        Facts::Thread(thread) => thread,
        Facts::Missing => return Answer(Err(Failure::Missing)),
        _ => return Answer(Err(Failure::Unavailable)),
    };
    if !thread.role.allows(action) {
        return Answer(Err(Failure::Denied));
    }
    let previous = thread.last.as_ref();
    if current.number != thread.round
        || previous.map_or(0, |d| d.version) != expected
        || expected == u32::MAX
    {
        return Answer(Err(Failure::Conflict));
    }
    if status(previous, current) != starts_from(action) {
        return Answer(Err(Failure::Conflict));
    }
    Effect::RecordDecision(Decision {
        current: current.clone(),
        thread_id: thread_id.into(),
        version: expected + 1,
        author: thread.actor,
        action: action.clone(),
    })
}
