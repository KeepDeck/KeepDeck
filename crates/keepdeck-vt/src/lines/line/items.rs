use std::ops::Range;

use super::super::LineShape;
use super::exceptions::{Exception, ExceptionError, Exceptions, CLUSTER, EMPTY_RUN, GAP, UNIT};
use super::Encoded;
use crate::width::{self, CLUSTER_CAP};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ItemError {
    Layout(ExceptionError),
    Order,
    Inside,
    Split,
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
    end: u32,
    empties: u32,
}

impl<'a> Items<'a> {
    pub(super) fn new(text: &'a str, layout: &'a [u8], cells: u32, end: u32) -> Self {
        Self {
            text,
            pos: 0,
            exceptions: Exceptions::new(layout),
            pending: None,
            at: 0,
            cells,
            end,
            empties: 0,
        }
    }

    fn empty(&mut self) -> Result<Item, ItemError> {
        let byte = self
            .text
            .as_bytes()
            .get(self.pos)
            .copied()
            .ok_or(ItemError::Spaces)?;
        if byte != b' ' {
            return Err(ItemError::Spaces);
        }
        let end_pos = self.pos.checked_add(1).ok_or(ItemError::Overflow)?;
        let end_at = self.at.checked_add(1).ok_or(ItemError::Overflow)?;
        if end_at > self.cells {
            return Err(ItemError::PastCells);
        }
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
        let index = points.checked_sub(1).ok_or(ItemError::Text)?;
        let (offset, last) = rest.char_indices().nth(index).ok_or(ItemError::Text)?;
        let end = self
            .pos
            .checked_add(offset)
            .and_then(|at| at.checked_add(last.len_utf8()))
            .ok_or(ItemError::Overflow)?;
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
        if self.at < self.end && self.end < end_at {
            return Err(ItemError::Split);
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
        if self.end > self.cells {
            return Err(ItemError::PastCells);
        }
        if self.at == self.end && self.end < self.cells {
            return Ok(None);
        }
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
        let mut points = 1;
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
                    points = Self::cluster_count(exception.value)?;
                    Position::Cluster
                }
                (Position::Start, GAP) => {
                    if exception.value == 0 {
                        return Err(ItemError::Zero);
                    }
                    gap = Some((exception.value, exception.style));
                    Position::Gap
                }
                (Position::Start | Position::Gap, UNIT) => {
                    if exception.value == 0 {
                        return Err(ItemError::Zero);
                    }
                    unit = exception.value;
                    Position::Unit
                }
                (Position::Unit, CLUSTER) => {
                    points = Self::cluster_count(exception.value)?;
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
                if end > self.text.len() {
                    return Err(ItemError::Spaces);
                }
                self.empties = empty_run;
                Ok(Some(self.empty()?))
            }
            Position::Start | Position::Cluster => self.finish_item(1, false, None, points),
            Position::Unit | Position::UnitCluster => self.finish_item(unit, true, gap, points),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LayoutError {
    Items(ItemError),
    GapStyle,
    GapWidth,
    UnitWidth,
    UnitFlag,
}

fn check_item(text: &str, item: &Item, shape: LineShape, styles: usize) -> Result<(), LayoutError> {
    if item.columns <= 2 && item.gap.is_none() {
        return Ok(());
    }
    let cluster = text
        .get(item.text.clone())
        .ok_or(LayoutError::Items(ItemError::Text))?;
    let span = width::span(cluster, usize::MAX);
    if item.columns > 2 {
        let columns =
            usize::try_from(item.columns).map_err(|_| LayoutError::Items(ItemError::Overflow))?;
        if columns > span.max(2) {
            return Err(LayoutError::UnitWidth);
        }
    }
    if let Some((gap, style)) = item.gap {
        let style = usize::try_from(style).map_err(|_| LayoutError::Items(ItemError::Overflow))?;
        if style >= styles {
            return Err(LayoutError::GapStyle);
        }
        let gap = usize::try_from(gap).map_err(|_| LayoutError::Items(ItemError::Overflow))?;
        if gap == 0 || gap >= span.min(usize::from(shape.width)) {
            return Err(LayoutError::GapWidth);
        }
    }
    Ok(())
}

pub(crate) fn check_layout(
    line: Encoded<'_>,
    shape: LineShape,
    styles: usize,
) -> Result<(), LayoutError> {
    let mut items = Items::new(line.text, line.layout, shape.cells, shape.cells);
    let mut has_unit = false;
    while let Some(item) = items.try_next().map_err(LayoutError::Items)? {
        if item.unit {
            has_unit = true;
        }
        check_item(line.text, &item, shape, styles)?;
    }
    if has_unit != shape.has_unit {
        return Err(LayoutError::UnitFlag);
    }
    Ok(())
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
