use super::{Effect, Facts};
use keepdeck_discussions_api::{
    Author, Decision, Failure, PublishedMessage, Reply, ReviewPage, ReviewRound, Thread,
    ThreadAction, ThreadStatus,
};

pub(crate) fn valid_page(page: &ReviewPage) -> bool {
    match page {
        ReviewPage::Threads { after } => *after >= 0,
        ReviewPage::Replies { thread_id, after } => !thread_id.is_empty() && *after >= 0,
        ReviewPage::Decisions { thread_id, .. } => !thread_id.is_empty(),
        ReviewPage::Rounds { .. } => true,
    }
}

pub(crate) fn status(previous: Option<&Decision>, current: &ReviewRound) -> ThreadStatus {
    match previous {
        Some(d) if d.action == ThreadAction::Accept => ThreadStatus::Closed,
        Some(d) if d.action == ThreadAction::Ready && d.current == *current => ThreadStatus::Ready,
        _ => ThreadStatus::Open,
    }
}

pub(crate) fn describe(
    root: PublishedMessage,
    current: &ReviewRound,
    last: Option<Decision>,
    owns: bool,
    presenter: bool,
) -> Thread {
    let status = status(last.as_ref(), current);
    Thread {
        root,
        status,
        version: last.map_or(0, |d| d.version),
        can_mark_ready: presenter && status == ThreadStatus::Open,
        can_decide: owns && status == ThreadStatus::Ready,
        can_reopen: owns && status == ThreadStatus::Closed,
    }
}

pub(crate) struct Current {
    pub actor: Author,
    pub owns_root: bool,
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
    use ThreadAction::*;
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
    if !matches!(action, Ready) && !thread.owns_root {
        return Answer(Err(Failure::Denied));
    }
    let previous = thread.last.as_ref();
    if current.number != thread.round
        || previous.map_or(0, |d| d.version) != expected
        || expected == u32::MAX
    {
        return Answer(Err(Failure::Conflict));
    }
    let allowed = status(previous, current)
        == match action {
            Ready => ThreadStatus::Open,
            Accept | Return { .. } => ThreadStatus::Ready,
            Reopen => ThreadStatus::Closed,
        };
    if !allowed {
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
