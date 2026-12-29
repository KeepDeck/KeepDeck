use super::{Effect, Facts};
use keepdeck_discussions_api::{Author, Decision, Failure, Reply, ReviewRound, ThreadAction};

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
    let closed = previous.is_some_and(|d| d.action == Accept);
    let ready = previous.is_some_and(|d| d.action == Ready && d.current == *current);
    let allowed = match action {
        Ready => !closed && !ready,
        Accept | Return { .. } => ready,
        Reopen => closed,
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
