use std::ops::Range;

use super::exceptions::{Exception, ExceptionError, Exceptions, CLUSTER, EMPTY_RUN, GAP, UNIT};
use crate::width::CLUSTER_CAP;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ItemError {
    Layout(ExceptionError),
    Order,
    Inside,
    Zero,
    Cluster,
    Overflow,
    PastCells,
    Spaces,
    Text,
    Leftover,
}

/// One item of a line as read back.
pub(super) struct Item {
    /// Its first cell's offset.
    pub(super) at: u32,
    /// 1, or a unit's columns.
    pub(super) columns: u32,
    pub(super) unit: bool,
    pub(super) empty: bool,
    /// Its text's bytes.
    pub(super) text: Range<usize>,
    /// The gap the unit left before it: its width and style.
    pub(super) gap: Option<(u32, u32)>,
}

impl Item {
    /// Cell `at`, a column a unit lost to a width narrower than it: laid
    /// as an empty cell in its style, at the start of the rows after the
    /// unit.
    pub(super) fn lost(at: u32) -> Self {
        Self {
            at,
            columns: 1,
            unit: false,
            empty: true,
            text: 0..0,
            gap: None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Position {
    Start,
    EmptyRun,
    Cluster,
    Gap,
    Unit,
    UnitCluster,
}

/// A line's items, in order.
pub(super) struct Items<'a> {
    text: &'a str,
    pos: usize,
    exceptions: Exceptions<'a>,
    pending: Option<Result<Exception, ExceptionError>>,
    at: u32,
    cells: u32,
    empties: u32,
}

impl<'a> Items<'a> {
    pub(super) fn new(text: &'a str, layout: &'a [u8], cells: u32) -> Self {
        Self {
            text,
            pos: 0,
            exceptions: Exceptions::new(layout),
            pending: None,
            at: 0,
            cells,
            empties: 0,
        }
    }

    fn empty(&mut self) -> Result<Item, ItemError> {
        let end_pos = self.pos.checked_add(1).ok_or(ItemError::Overflow)?;
        let end_at = self.at.checked_add(1).ok_or(ItemError::Overflow)?;
        if end_at > self.cells {
            return Err(ItemError::PastCells);
        }
        self.text.get(self.pos..end_pos).ok_or(ItemError::Spaces)?;
        let remaining = self.empties.checked_sub(1).ok_or(ItemError::Order)?;
        let item = Item {
            at: self.at,
            columns: 1,
            unit: false,
            empty: true,
            text: self.pos..end_pos,
            gap: None,
        };
        self.empties = remaining;
        self.pos = end_pos;
        self.at = end_at;
        Ok(item)
    }

    fn peek_exception(&mut self) -> Result<Option<Exception>, ItemError> {
        if self.pending.is_none() {
            match self.exceptions.try_next() {
                Ok(Some(exception)) => self.pending = Some(Ok(exception)),
                Ok(None) => return Ok(None),
                Err(error) => self.pending = Some(Err(error)),
            }
        }
        match self.pending.as_ref() {
            Some(Ok(exception)) => Ok(Some(*exception)),
            Some(Err(error)) => Err(ItemError::Layout(*error)),
            None => Ok(None),
        }
    }

    fn take_exception(&mut self) -> Result<Option<Exception>, ItemError> {
        match self.pending.take() {
            Some(Ok(exception)) => Ok(Some(exception)),
            Some(Err(error)) => Err(ItemError::Layout(error)),
            None => self.exceptions.try_next().map_err(ItemError::Layout),
        }
    }

    fn check_no_exception_before(&mut self, end_at: u32) -> Result<(), ItemError> {
        match self.pending.as_ref() {
            Some(Ok(next)) if next.at < end_at => Err(ItemError::Inside),
            Some(Err(error)) => Err(ItemError::Layout(*error)),
            _ => Ok(()),
        }
    }

    fn cluster_count(value: u32) -> Result<usize, ItemError> {
        let count = usize::try_from(value).map_err(|_| ItemError::Overflow)?;
        if !(2..=CLUSTER_CAP).contains(&count) {
            return Err(ItemError::Cluster);
        }
        Ok(count)
    }

    fn take_text(&self, points: usize) -> Result<Range<usize>, ItemError> {
        let rest = self.text.get(self.pos..).ok_or(ItemError::Text)?;
        let mut taken = 0usize;
        let mut boundary = rest.len();
        for (offset, _) in rest.char_indices() {
            if taken == points {
                boundary = offset;
                break;
            }
            taken += 1;
        }
        if taken != points {
            return Err(ItemError::Text);
        }
        let end = self.pos.checked_add(boundary).ok_or(ItemError::Overflow)?;
        self.text.get(self.pos..end).ok_or(ItemError::Text)?;
        Ok(self.pos..end)
    }

    fn finish_item(
        &mut self,
        columns: u32,
        unit: bool,
        gap: Option<(u32, u32)>,
        points: usize,
    ) -> Result<Option<Item>, ItemError> {
        let end_at = self.at.checked_add(columns).ok_or(ItemError::Overflow)?;
        if end_at > self.cells {
            return Err(ItemError::PastCells);
        }
        self.check_no_exception_before(end_at)?;
        let text = self.take_text(points)?;
        let end = text.end;
        let item = Item {
            at: self.at,
            columns,
            unit,
            empty: false,
            text,
            gap,
        };
        self.pos = end;
        self.at = end_at;
        Ok(Some(item))
    }

    fn finish(&mut self) -> Result<Option<Item>, ItemError> {
        if self.peek_exception()?.is_some() {
            return Err(ItemError::Leftover);
        }
        if self.pos != self.text.len() {
            return Err(ItemError::Leftover);
        }
        Ok(None)
    }

    pub(super) fn try_next(&mut self) -> Result<Option<Item>, ItemError> {
        if self.empties > 0 {
            return self.empty().map(Some);
        }
        if self.at > self.cells {
            return Err(ItemError::PastCells);
        }
        if self.at == self.cells {
            return self.finish();
        }
        let mut state = Position::Start;
        let mut empty_run = 0;
        let mut cluster = 0;
        let mut gap = None;
        let mut unit = 0;
        while let Some(next) = self.peek_exception()? {
            if next.at > self.at {
                break;
            }
            if next.at < self.at {
                return Err(ItemError::Inside);
            }
            let exception = self.take_exception()?.ok_or(ItemError::Order)?;
            state = match (state, exception.kind) {
                (Position::Start, EMPTY_RUN) => {
                    if exception.value == 0 {
                        return Err(ItemError::Zero);
                    }
                    empty_run = exception.value;
                    Position::EmptyRun
                }
                (Position::Start, CLUSTER) => {
                    cluster = exception.value;
                    let _ = Self::cluster_count(cluster)?;
                    Position::Cluster
                }
                (Position::Start, GAP) => {
                    if exception.value == 0 {
                        return Err(ItemError::Zero);
                    }
                    gap = Some((exception.value, exception.style));
                    Position::Gap
                }
                (Position::Start, UNIT) => {
                    if exception.value == 0 {
                        return Err(ItemError::Zero);
                    }
                    unit = exception.value;
                    Position::Unit
                }
                (Position::Gap, UNIT) => {
                    if exception.value == 0 {
                        return Err(ItemError::Zero);
                    }
                    unit = exception.value;
                    Position::Unit
                }
                (Position::Unit, CLUSTER) => {
                    cluster = exception.value;
                    let _ = Self::cluster_count(cluster)?;
                    Position::UnitCluster
                }
                _ => return Err(ItemError::Order),
            };
        }
        match state {
            Position::Gap => Err(ItemError::Order),
            Position::EmptyRun => {
                let end_at = self.at.checked_add(empty_run).ok_or(ItemError::Overflow)?;
                if end_at > self.cells {
                    return Err(ItemError::PastCells);
                }
                self.check_no_exception_before(end_at)?;
                let count = usize::try_from(empty_run).map_err(|_| ItemError::Overflow)?;
                let end = self.pos.checked_add(count).ok_or(ItemError::Overflow)?;
                let spaces = self
                    .text
                    .as_bytes()
                    .get(self.pos..end)
                    .ok_or(ItemError::Spaces)?;
                if spaces.iter().any(|&byte| byte != b' ') {
                    return Err(ItemError::Spaces);
                }
                self.empties = empty_run;
                Ok(Some(self.empty()?))
            }
            Position::Start => self.finish_item(1, false, None, 1),
            Position::Cluster => {
                let points = Self::cluster_count(cluster)?;
                self.finish_item(1, false, None, points)
            }
            Position::Unit | Position::UnitCluster => {
                let points = if state == Position::UnitCluster {
                    Self::cluster_count(cluster)?
                } else {
                    1
                };
                self.finish_item(unit, true, gap, points)
            }
        }
    }
}

impl Iterator for Items<'_> {
    type Item = Item;

    fn next(&mut self) -> Option<Item> {
        self.try_next()
            .expect("a verified line's items are whole and ordered")
    }
}

#[cfg(test)]
mod tests;
