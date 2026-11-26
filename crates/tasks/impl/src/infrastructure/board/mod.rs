//! A board's machine at work: its handler, through the store's port, and
//! request-reply over its events (`keepdeck_fsm_runtime::request`) — the
//! machine names each caller's ask and each lifecycle command, and replies
//! by effects the handler hands on.

pub mod delta;
pub mod doors;
pub mod handler;
pub mod hub;
pub mod port;
pub mod publisher;
pub mod registry;
pub mod wire;

use keepdeck_fsm_runtime::request;

use crate::domain::machine::{Answer, AskId, CommandId, Event, Forgot, State};

/// A running board, for the intents it is asked and the events it is told.
pub type Requester = request::Requester<State, Event, AskId, Answer>;

/// The callers' answers still awaited, by ask.
pub type PendingReplies = request::PendingReplies<AskId, Answer>;

/// The lifecycle's forget commands still awaited, by command.
pub type PendingCommands = request::PendingReplies<CommandId, Forgot>;
