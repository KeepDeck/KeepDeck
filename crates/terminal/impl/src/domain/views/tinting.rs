//! The tints of a view's search on the history's part of its frame.
//!
//! - **Found with the rows.** Each pass that reads rows for a frame searches
//!   their lines before it asks for the next record, while theirs is in
//!   memory ([`Tints`]): no record is read for the rows and then again for
//!   the hits. What is found waits with the rows, and is dropped with the
//!   target. The screen's lines may be written over, and are searched only
//!   as the frame is shown.
//! - **Asked for with the frame.** The rows taken from the frame on screen
//!   bring its hits with them. Those of another search are of no use: the
//!   lines are read again, and a record missing for that holds the frame
//!   back as one of a row does.
//! - **Never another search's.** A frame on screen tinted for another query,
//!   or with other options, is shown again at once with what memory tells of
//!   this one, while the rest is read ([`Row::owes_tints`]). That frame asks
//!   for nothing. A read for the search before is withdrawn.
//! - **The hit the search stands on** changes no tint but by its colour:
//!   nothing of the history is searched for it.
//! - **A refused record costs its hits alone.** The frame shows its text
//!   without them, and the record is not asked for again until the view has
//!   another target or another search. A frame whose own text was refused
//!   asks for no hits either.

use std::ops::Range;
use std::sync::Arc;

use keepdeck_vt::{Need, Reserve, VtEmulator};

use super::seating::{Miss, Seat, Stamp};
use super::{Draw, FrameRead, Row, ViewId, Views};
use crate::domain::frame::shown::Painted;
use crate::domain::frame::TextPoint;
use crate::domain::search::{Finding, Found, Needle, Tints};

/// What is laid over a frame's rows that a record is read for.
#[derive(Clone, Debug, PartialEq)]
pub enum Laid {
    /// The corner of its rectangle on the row of this cell
    /// ([`super::corners`]).
    Corner(TextPoint),
    /// The hits of this needle.
    Tints(Needle),
}

/// The hits found for the frame a view is making.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Tinting {
    /// With the screen they were found on.
    begun: Option<(Stamp, Arc<Tints>)>,
    /// The record that could not be read for this needle.
    refused: Option<(Needle, Reserve)>,
}

impl Tinting {
    /// The frame they were for is shown, or is not to be.
    pub(super) fn drop_begun(&mut self) {
        self.begun = None;
    }

    /// The record of `need`, asked for to find `needle`, could not be read.
    pub(super) fn refuse(&mut self, needle: Needle, need: Need) {
        self.refused = Some((needle, need.reserve));
    }

    /// What could not be read may be asked for again.
    pub(super) fn forgive(&mut self) {
        self.refused = None;
    }

    fn refused(&self, needle: &Needle) -> Option<Reserve> {
        let (of, reserve) = self.refused.as_ref()?;
        (of == needle).then_some(*reserve)
    }
}

impl Draw {
    /// What its search looks for, if it has one.
    pub(crate) fn needle(&self) -> Option<&Needle> {
        self.found.as_deref().and_then(Found::needle)
    }
}

impl Row {
    fn needle(&self) -> Option<&Needle> {
        self.finding.as_ref().map(Finding::found).and_then(Found::needle)
    }

    /// Whether its frame waits for hits of a search it does not run any more.
    pub(super) fn waits_for_gone_tints(&self) -> bool {
        match &self.read {
            FrameRead::Waiting {
                laid: Some(Laid::Tints(needle)),
                ..
            } => self.needle() != Some(needle),
            _ => false,
        }
    }

    /// Whether the frame on screen is tinted for another search than its own.
    pub(super) fn shows_other_tints(&self) -> bool {
        self.published
            .as_ref()
            .is_some_and(|published| published.needle() != self.needle())
    }

    /// Whether only a whole frame brings the tints that the one on screen
    /// lacks: it may ask for what they take, which one only refreshed does
    /// not. Not while a read is waited for, nor once one was refused.
    pub(super) fn owes_tints(&self) -> bool {
        let (Some(needle), Some(published)) = (self.needle(), &self.published) else {
            return false;
        };
        let reads = !matches!(
            self.read,
            FrameRead::Waiting { .. } | FrameRead::Failed { .. }
        );
        reads && !published.tinted(needle)
    }

    /// The hits of `needle` known by now that a text from `from` on begins
    /// with, on a screen stamped `now`: those found for the frame it is
    /// making, else those of the frame on screen — with lines passed over
    /// there only while their record is refused, or as they are, for a frame
    /// that `takes` what there is.
    fn tints(&self, needle: &Needle, from: TextPoint, now: &Stamp, takes: bool) -> Option<&Tints> {
        let begun = self.tinting.begun.as_ref();
        let begun = begun
            .filter(|(stamp, tints)| stamp.keeps(now, tints.start().line))
            .map(|(_, tints)| &**tints);
        let refused = || {
            matches!(self.read, FrameRead::Failed { .. }) || self.tinting.refused(needle).is_some()
        };
        let shown = self.published.as_ref().and_then(|published| published.tints());
        let shown = shown.filter(|tints| takes || !tints.lacks() || refused());
        begun
            .into_iter()
            .chain(shown)
            .find(|tints| tints.leads(needle, from))
    }
}

impl Views {
    /// Whether the hits of `draw`'s search on `text`, what the history's rows
    /// of its frame show, are all found.
    pub(super) fn tinted(&self, draw: &Draw, text: Option<Range<TextPoint>>, now: &Stamp) -> bool {
        let (Some(needle), Some(text)) = (draw.needle(), text) else {
            return true;
        };
        self.rows
            .get(&draw.view)
            .and_then(|row| row.tints(needle, text.start, now, false))
            .is_some_and(|tints| tints.covers(needle, &text))
    }

    /// Find the hits of `draw`'s search on the history's rows that are there
    /// for its frame at `seat`, `painted`'s among them, or the record missing
    /// for it: the next call goes on from there.
    pub(crate) fn tint(
        &mut self,
        screen: &mut VtEmulator,
        draw: &Draw,
        seat: &Seat,
        painted: &Painted<'_>,
    ) -> Result<(), Miss> {
        let (Some(needle), Some(row)) = (draw.needle(), self.rows.get_mut(&draw.view)) else {
            return Ok(());
        };
        let begun = row.gathering.as_ref();
        let Some(text) = begun.and_then(|begun| begun.text(painted)) else {
            return Ok(());
        };
        let mut tints = row
            .tints(needle, text.start, &seat.stamp, false)
            .cloned()
            .unwrap_or_else(|| Tints::new(needle.clone(), text.start));
        let failed = matches!(row.read, FrameRead::Failed { .. });
        let refused = row.tinting.refused(needle);
        let searched = tints.search(screen, text.end, |need| {
            failed || refused == Some(need.reserve)
        });
        row.tinting.begun = Some((seat.stamp, Arc::new(tints)));
        searched.map_err(Miss::Tints)
    }

    /// The hits of `draw`'s search to tint on `text`, what the history's rows
    /// of its frame show, on the screen stamped `now`: for a frame only
    /// refreshed, those that memory tells.
    pub(crate) fn tints_on(
        &self,
        screen: &mut VtEmulator,
        draw: &Draw,
        text: &Range<TextPoint>,
        now: &Stamp,
    ) -> Option<Tints> {
        let needle = draw.needle()?;
        let row = self.rows.get(&draw.view)?;
        let mut tints = row
            .tints(needle, text.start, now, true)
            .cloned()
            .unwrap_or_else(|| Tints::new(needle.clone(), text.start));
        // What is not found yet is asked for by a whole frame.
        let _ = tints.search(screen, text.end, |_| false);
        tints.cut(text);
        Some(tints)
    }

    /// Whether `view` shows a frame tinted for another search than its own.
    pub(crate) fn shows_other_tints(&self, view: ViewId) -> bool {
        self.rows.get(&view).is_some_and(Row::shows_other_tints)
    }
}
