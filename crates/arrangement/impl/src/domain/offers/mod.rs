//! What a team's ⋯ offers of its shape: whether each item can be chosen
//! now, and why not when it cannot. The page greys an item by it, and the
//! machine refuses an intent by the same answer.
//!
//! The rules it holds:
//!
//! - NOTHING IS OFFERED BEFORE THE SHAPES' FILE IS READ. A shape chosen then
//!   would stand over the row the file keeps for the team — the file's row
//!   joins only where the machine holds none — and its Undo would take back
//!   to the even grid, not to that row. Every item is refused `NotRead`,
//!   before any other code, and so is a divider's gesture.
//! - THE EVEN GRID IS OFFERED OFF THE EVEN GRID. A team in it — or in a row
//!   this build cannot read, which lays as the even grid with no mark — is
//!   refused `AlreadyEven`.
//! - LEAD + OTHERS LAYS `LEAD_OTHERS` MEMBERS AROUND A LEAD. Every member is
//!   counted, the hidden ones too: the shape holds their places. Fewer is
//!   `TooFew`, more is `TooMany` — each with the bound it missed, so what
//!   says it names the bound this rule holds — and then a team with no lead
//!   is `NoLead`, in that order.
//! - UNDO IS OFFERED WHILE THE TEAM HAS A STEP. With none, `NothingToUndo`.

#[cfg(test)]
mod tests;

use std::ops::RangeInclusive;

use keepdeck_lifecycle_api::PaneId;
use serde::Serialize;
use ts_rs::TS;

use super::lead::lead_of;
use super::machine::Refusal;
use super::reconcile::Member;
use super::shape::{Shape, Step};

/// The least and the most members lead + others lays: with more, the
/// others' stack in the least window would leave each a line.
pub const LEAD_OTHERS: RangeInclusive<usize> = 2..=7;

/// Whether an item of a team's ⋯ can be chosen now: `Open`, or `Refused`
/// with why.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "arrangement/")]
pub enum Offer {
    Open,
    Refused { refusal: Refusal },
}

/// The shape's items of a team's ⋯, each as it is offered: the even grid,
/// lead + others, and Undo.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "arrangement/")]
pub struct Offers {
    pub even: Offer,
    pub lead_others: Offer,
    pub undo: Offer,
}

/// How a team's ⋯ offers its shape's items: the shapes' file `read` or
/// not, the team in `shape`, reconciled with its `members` in the deck's
/// order, `undo` its step if it has one.
pub fn offers(read: bool, shape: &Shape, members: &[Member], undo: Option<&Step>) -> Offers {
    Offers {
        even: Offer::of(even_grid(read, shape)),
        lead_others: Offer::of(lead_around(read, members)),
        undo: Offer::of(undo_step(read, undo)),
    }
}

/// Whether a team's shape can be chosen at all — an item of its ⋯ or a
/// divider's gesture: only once the shapes' file is `read`.
pub fn read_first(read: bool) -> Result<(), Refusal> {
    if read {
        Ok(())
    } else {
        Err(Refusal::NotRead)
    }
}

/// Whether the even grid can be chosen for a team in `shape`, the shapes'
/// file `read` or not.
pub fn even_grid(read: bool, shape: &Shape) -> Result<(), Refusal> {
    read_first(read)?;
    match shape {
        Shape::Custom(_) => Ok(()),
        Shape::Even | Shape::Unreadable(_) => Err(Refusal::AlreadyEven),
    }
}

/// The lead lead + others lays the team of `members` around, the shapes'
/// file `read` or not, or why it lays none.
pub fn lead_around(read: bool, members: &[Member]) -> Result<PaneId, Refusal> {
    read_first(read)?;
    let (least, most) = (*LEAD_OTHERS.start(), *LEAD_OTHERS.end());
    if members.len() < least {
        return Err(Refusal::TooFew { least });
    }
    if members.len() > most {
        return Err(Refusal::TooMany { most });
    }
    lead_of(members).ok_or(Refusal::NoLead)
}

/// The step Undo takes back, the shapes' file `read` or not, or why there
/// is none.
pub fn undo_step(read: bool, undo: Option<&Step>) -> Result<&Step, Refusal> {
    read_first(read)?;
    undo.ok_or(Refusal::NothingToUndo)
}

impl Offer {
    /// The item offered as `answer` says: open when it gives what the item
    /// needs, refused with its code when it does not.
    fn of<T>(answer: Result<T, Refusal>) -> Offer {
        match answer {
            Ok(_) => Offer::Open,
            Err(refusal) => Offer::Refused { refusal },
        }
    }
}
