//! The search's contracts with the page and the feeder: the page's Search
//! and Findings wire types, and the history facts a search reads.

use keepdeck_vt::LineNo;
use serde::Deserialize;
use ts_rs::TS;

use super::{Refusal, SearchOptions};

/// What the page asks of a view's search.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "terminal/")]
pub enum Search {
    Find {
        query: String,
        options: SearchOptions,
        offered: bool,
        asked: u32,
    },
    Older,
    Newer,
    End,
}

impl Search {
    /// The number of the Find it is; none for anything else.
    pub fn asked(&self) -> Option<u32> {
        match self {
            Search::Find { asked, .. } => Some(*asked),
            Search::Older | Search::Newer | Search::End => None,
        }
    }
}

/// What a view's search tells the page: codes and numbers, never words.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "terminal/")]
pub enum Findings {
    Counted {
        asked: u32,
        query: String,
        count: u32,
        current: Option<u32>,
        /// The history is still read, and the count grows; or a part of it is
        /// read again after a resize, and the count is not settled.
        scanning: bool,
        /// The count lacks lines that could not be read, or that the history
        /// lost for want of room, whether it still grows or not.
        incomplete: bool,
    },
    Refused {
        asked: u32,
        query: String,
        refusal: Refusal,
    },
    Ended {
        asked: u32,
    },
}

/// The lines a screen holds as a search reads them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct History {
    pub first: LineNo,
    pub live: LineNo,
    pub wipes: u64,
    /// Lines were dropped for want of room since the last wipe. Those past
    /// the history's limit are not lost, and the alternate screen loses none.
    pub lost: bool,
}

impl History {
    pub fn of(screen: &keepdeck_vt::VtEmulator) -> History {
        let view = screen.view();
        History {
            first: view.first(),
            live: view.live(),
            wipes: screen.wipes(),
            lost: screen.history_lost() && !screen.modes().alt_screen,
        }
    }
}
