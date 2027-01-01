use crate::{Message, ReviewRound};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Private editor state. The live grant supplies the author and checkout.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[ts(export, export_to = "discussionInputs/")]
pub struct ReviewInput {
    pub id: String,
    pub snapshot: String,
    pub round: Option<ReviewRound>,
    pub placement: InputPlacement,
    pub edit: Option<InputEdit>,
    pub body: String,
    pub path: String,
    pub quote: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
#[ts(export, export_to = "discussionInputs/")]
pub enum InputPlacement {
    Line {
        file: String,
        side: InputSide,
        first: u32,
        end: u32,
        origin: u32,
    },
    Reply {
        #[serde(rename = "threadId")]
        thread_id: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "discussionInputs/")]
pub enum InputSide {
    Before,
    After,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[ts(export, export_to = "discussionInputs/")]
pub struct InputEdit {
    pub message: Message,
    pub version: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
#[ts(export, export_to = "discussionInputs/")]
pub enum InputRequest {
    PrivateInputs,
    RememberInput {
        revision: String,
        input: Box<ReviewInput>,
    },
    DiscardInput {
        revision: String,
        id: String,
    },
}

#[derive(Debug, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "discussionInputs/")]
pub enum InputAnswer {
    PrivateInputs {
        revision: String,
        items: Vec<ReviewInput>,
    },
    InputChanged {
        revision: String,
    },
}
