use super::{Effect, Facts};
use keepdeck_discussions_api::{
    anchor::QUOTE_LIMIT, Failure, InputAnswer, InputPlacement, InputRequest, Reply,
};

const MAX_INPUTS: u32 = 8;
pub(crate) const SAVE_PREFIX: &str = "branch-input/";

fn token(value: &str) -> bool {
    value.len() == 36
        && value.bytes().enumerate().all(|(index, byte)| match index {
            8 | 13 | 18 | 23 => byte == b'-',
            _ => byte.is_ascii_hexdigit(),
        })
}

pub(crate) fn saved_input(key: &str) -> Option<&str> {
    key.strip_prefix(SAVE_PREFIX).filter(|id| token(id))
}

pub(crate) enum Observed {
    Inputs {
        revision: String,
        items: Vec<keepdeck_discussions_api::ReviewInput>,
    },
    Mutation {
        revision: String,
        count: u32,
        existing: bool,
        saved: bool,
    },
}

pub(crate) fn valid(request: &InputRequest) -> bool {
    match request {
        InputRequest::PrivateInputs => true,
        InputRequest::DiscardInput { revision, id } => token(revision) && token(id),
        InputRequest::RememberInput { revision, input } => {
            token(revision)
                && token(&input.id)
                && input.snapshot.len() == 64
                && input.snapshot.bytes().all(|b| b.is_ascii_hexdigit())
                && input
                    .round
                    .as_ref()
                    .is_none_or(|round| token(&round.review_uid) && round.number > 0)
                && input.edit.as_ref().is_none_or(|edit| {
                    input
                        .round
                        .as_ref()
                        .is_some_and(|round| edit.message.review_uid == round.review_uid)
                        && token(&edit.message.message_id)
                        && edit.version > 0
                })
                && input.path.len() <= 32 * 1024
                && input.quote.len() <= QUOTE_LIMIT
                && match &input.placement {
                    InputPlacement::Line {
                        file,
                        first,
                        end,
                        origin,
                        ..
                    } => {
                        !file.is_empty()
                            && file.len() <= 64 * 1024
                            && (*first..*end).contains(origin)
                    }
                    InputPlacement::Reply { thread_id } => {
                        token(thread_id) && input.round.is_some()
                    }
                }
        }
    }
}

pub(super) fn decide(request: &InputRequest, facts: Facts) -> Effect {
    match (request, facts) {
        (InputRequest::PrivateInputs, Facts::Input(Observed::Inputs { revision, items })) => {
            Effect::Answer(Ok(Reply::Input(InputAnswer::PrivateInputs {
                revision,
                items,
            })))
        }
        (
            InputRequest::RememberInput { revision, input },
            Facts::Input(Observed::Mutation {
                revision: actual,
                count,
                existing,
                saved,
            }),
        ) => {
            if revision != &actual || saved {
                Effect::Answer(Err(Failure::Conflict))
            } else if (!existing && count >= MAX_INPUTS)
                || input.body.len() > super::storage::MAX_BODY
            {
                Effect::Answer(Err(Failure::QuotaExceeded))
            } else {
                Effect::WriteInput
            }
        }
        (
            InputRequest::DiscardInput { revision, .. },
            Facts::Input(Observed::Mutation {
                revision: actual, ..
            }),
        ) => {
            if revision == &actual {
                // Advance even if this input never reached disk. An earlier
                // write could still be waiting for the transaction.
                Effect::WriteInput
            } else {
                Effect::Answer(Err(Failure::Conflict))
            }
        }
        _ => Effect::Answer(Err(Failure::Unavailable)),
    }
}
