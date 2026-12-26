//! Role delivery for one launch of one pane. The accepted main conversation
//! may change without replacing the process. A hook can both report a
//! compaction and ask for text, so those two facts arrive in a single event.
//!
//! Only the requested form travels out. The renderer reads the current
//! catalog when filling it. Edits and ordinary mail are not events here.

use keepdeck_fsm::{stay, to, Next};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[cfg(test)]
mod tests;

/// Provisional growth interval, measured in live context tokens.
const INTERVAL: u32 = 50_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "roles/", rename = "RoleCoverage")]
pub enum Coverage {
    /// Only conversation history can carry the full role.
    History,
    /// The launch installed it for the first conversation alone.
    Conversation,
    /// The CLI applies it to every conversation in this process.
    Process,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "roles/", rename = "RoleForm")]
pub enum Form {
    Full,
    Core,
}

/// Unique within a launch, even across a clear or a failed delivery.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "roles/", rename = "RoleDelivery")]
pub struct Delivery {
    #[ts(type = "number")]
    pub number: u64,
    pub form: Form,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct State {
    coverage: Coverage,
    uncovered: bool,
    conversation: Option<String>,
    baseline: Option<u32>,
    current: Option<u32>,
    pending: Option<Form>,
    in_flight: Option<Delivery>,
    issued: u64,
}

impl State {
    pub fn launch(coverage: Coverage) -> Self {
        Self {
            coverage,
            uncovered: false,
            conversation: None,
            baseline: None,
            current: None,
            pending: (coverage == Coverage::History).then_some(Form::Full),
            in_flight: None,
            issued: 0,
        }
    }

    fn observe(&mut self, compacted: bool, tokens: Option<u32>) {
        if compacted {
            // Previous text (including a reply still on the way) cannot
            // cover this compaction. Old sizes no longer describe the window.
            self.in_flight = None;
            self.pending = Some(if self.uncovered || self.coverage == Coverage::History {
                Form::Full
            } else {
                Form::Core
            });
            self.baseline = None;
            self.current = None;
        }
        if let Some(size) = tokens.filter(|size| *size > 0) {
            self.current = Some(size);
            // Some CLIs report the smaller window before (or without)
            // the compaction hook. A drop alone never requests a reminder.
            let start = self.baseline.unwrap_or(size).min(size);
            self.baseline = Some(start);
            if size - start >= INTERVAL {
                self.pending.get_or_insert(Form::Core);
            }
        }
    }
}

#[derive(Debug, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "roles/", rename = "RoleSessionEvent")]
pub enum Event {
    /// Only the accepted main conversation, never a hook's claim by itself.
    Bound { conversation: String },
    /// A live observation. None as the conversation is reserved for an
    /// authenticated launch hook before the main conversation is known.
    Observe {
        conversation: Option<String>,
        compacted: bool,
        tokens: Option<u32>,
        #[serde(rename = "canDeliver")]
        can_deliver: bool,
        // Only a negative report from the plugin can override a plan.
        #[ts(optional)]
        installed: Option<bool>,
    },
    /// Returned to the same launch as the offer, including on timeout.
    Replied {
        #[ts(type = "number")]
        number: u64,
        delivered: bool,
    },
}

/// A service can confirm a system installation only for the exact
/// conversation in this event, independently of the launch plan.
pub fn update(state: &State, (event, confirmed): (Event, bool)) -> Next<State, Delivery> {
    let mut next = state.clone();
    match event {
        Event::Bound { conversation: id } => {
            if state.conversation.as_ref() == Some(&id) {
                return stay();
            }
            if confirmed {
                next = State::launch(Coverage::Conversation);
                next.issued = state.issued;
            } else if state.conversation.is_some() {
                let coverage = match state.coverage {
                    Coverage::Process => Coverage::Process,
                    Coverage::Conversation | Coverage::History => Coverage::History,
                };
                next = State::launch(coverage);
                next.issued = state.issued;
            }
            next.conversation = Some(id);
        }
        Event::Observe {
            conversation,
            compacted,
            tokens,
            can_deliver,
            installed,
        } => {
            if state.conversation != conversation {
                // A verified main hook can beat the independent identity
                // reporter. Keep its offer local to this launch and id.
                // A different accepted binding discards it. Only a service
                // confirmation can also authorize a switch before binding.
                if !can_deliver || (state.conversation.is_some() && !confirmed) {
                    return stay();
                }
                // A service-confirmed main thread can precede its own
                // identity reporter, including after a client-side clear.
                if confirmed {
                    next = State::launch(Coverage::Conversation);
                    next.issued = state.issued;
                }
                next.conversation = conversation;
            }
            // The missed installation belongs to this conversation.
            // Repeated reports leave an acknowledged role in history.
            if can_deliver
                && installed == Some(false)
                && !confirmed
                && next.coverage != Coverage::History
                && !next.uncovered
            {
                next.uncovered = true;
                next.pending = Some(Form::Full);
            }
            next.observe(compacted, tokens);
            if can_deliver && next.in_flight.is_none() {
                if let Some(form) = next.pending {
                    next.issued += 1;
                    let delivery = Delivery {
                        number: next.issued,
                        form,
                    };
                    next.in_flight = Some(delivery);
                    return to(next).run(delivery);
                }
            }
        }
        Event::Replied { number, delivered } => {
            if state.in_flight.map(|offer| offer.number) != Some(number) {
                return stay();
            }
            next.in_flight = None;
            if delivered && state.pending == state.in_flight.map(|offer| offer.form) {
                next.pending = None;
                next.baseline = next.current;
            }
        }
    }
    if next == *state {
        stay()
    } else {
        to(next)
    }
}
