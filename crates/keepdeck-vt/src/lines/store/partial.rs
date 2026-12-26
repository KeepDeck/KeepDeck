//! Taking only the tail of the newest held line when a resize needs fewer
//! rows than that line has at the store's width, and taking that tail back
//! unchanged once a resize sends it above the screen again. A line held
//! whole meanwhile is divided at one boundary, which a taller screen moves
//! toward the line's start and a lower one toward its end; one that needs all
//! that is before it takes that as the head of the same line (`pull_head`).

use std::num::NonZeroUsize;

use super::super::block::count_line;
use super::super::line::{
    layout_until, rows_at, same_links, Encoded, LinePrefix, LineText, Links, RowWindow, Shape,
};
use super::super::pack::Source;
use super::{body, Clip, Line, LineStore, Need, Pulled, Returned};
use crate::{LineNo, Row};

pub(super) struct Cut {
    pub(super) number: u64,
    pub(super) rows: Vec<Row>,
    /// The boundary the rows start at.
    pub(super) clip: Clip,
}

impl Clip {
    /// The boundary at cell `k` of `line`, of `shape`, laid out at `width`
    /// and counting `arrival` rows whole; none when no item starts there, as
    /// inside a unit. The gaps units left where the line arrived are rows'
    /// ends its layout alone tells.
    fn new(line: Encoded<'_>, shape: Shape, arrival: u32, k: u32, width: usize) -> Option<Self> {
        let empties = LineText::new(line, LinePrefix::all(shape)).boundary(k)?;
        Some(Self {
            k,
            free: empties.min(u32::try_from(width).unwrap_or(u32::MAX)),
            owed: arrival - capped_arrival(shape, line.layout, k, arrival),
        })
    }
}

impl LineStore {
    /// Takes only the last `need` rows of the newest held line when it is
    /// taller at the store's width and the cut starts a whole item; leaves
    /// that line its prefix under the same number and returns the tail as a
    /// new line after it. A line whose body is its own stays whole with a
    /// boundary until the store changes it, and another cut of it moves the
    /// boundary. Invalid cuts fall back to `pull`.
    pub(crate) fn split_last(&mut self, need: usize) -> Option<Pulled> {
        // A boundary ends a row at the width its block is laid out at.
        if self.blocks.back()?.laid != self.width && !self.resolve_clip() {
            return None;
        }
        let cut = self.cut_last(need)?;
        let own_source = self
            .blocks
            .back()
            .is_some_and(|block| block.source().is_ok());
        if own_source {
            let tail = u32::try_from(cut.rows.len()).ok()?;
            let block = self.blocks.back()?;
            let left = block.rows(block.end - 1).checked_sub(tail)?;
            self.divide_last(left, Some(cut.clip))?;
        } else {
            self.seal_last(cut.clip.k)?;
            self.clip = None;
        }
        Some(Pulled {
            number: cut.number + 1,
            start: (LineNo(cut.number), cut.clip.k),
            rows: cut.rows,
            arrival: None,
            hash: None,
            head: false,
        })
    }

    /// Where the newest held line goes on in the ring, when it does.
    pub(crate) fn boundary(&self) -> Option<(LineNo, u32)> {
        let clip = self.clip?;
        let block = self.blocks.back()?;
        Some((LineNo(block.number(block.end - 1)), clip.k))
    }

    /// Takes `rows`, the ring's first ones, back into the newest held line
    /// when they are the first rows of its tail as they were given: the same
    /// cells, wrapped the same, and the line's last one as full. `ended` tells
    /// that their line ends with them, which only the line's end may do. None,
    /// with nothing changed, when no boundary stands or they differ. The rows
    /// are laid out with a link's presence alone and its address compared
    /// apart, so that no URI is copied.
    pub(crate) fn return_tail(&mut self, rows: &[Row], ended: bool) -> Option<Returned> {
        self.clip?;
        let limit = NonZeroUsize::new(rows.len())?;
        let width = self.width;
        let (number, shown, clip) = {
            let Self { blocks, cache, .. } = self;
            let block = blocks.back()?;
            if block.laid != width {
                return None;
            }
            let index = block.end - 1;
            let head = block.rows(index);
            let read = body::take_block(cache, block).ok()?;
            let view = read.bytes.view();
            let (line, shape) = body::line(block, &view, read.shapes, index);
            let whole = LinePrefix::all(shape);
            let (mut tail, mut starts) = (Vec::new(), Vec::new());
            let next = layout_until(
                line,
                whole,
                view.palette(),
                Links::Presence,
                RowWindow { width, skip: head, limit: Some(limit) },
                &mut tail,
                &mut starts,
            );
            let same = |was: &Row, is: &Row| {
                was.wrapped() == is.wrapped()
                    && was.cells().len() == is.cells().len()
                    && was
                        .cells()
                        .iter()
                        .zip(is.cells())
                        .all(|(was, is)| was.same_but_address(is))
            };
            let end = next.unwrap_or(shape.cells());
            if ended != next.is_none()
                || tail.len() != rows.len()
                || !tail.iter().zip(rows).all(|(was, is)| same(was, is))
                || ended && tail.last().map(Row::filled) != rows.last().map(Row::filled)
                || !same_links(line, view.palette(), &starts, end, rows)
            {
                return None;
            }
            let clip = match next {
                Some(k) => Some(Clip::new(line, shape, block.arrival(index), k, width)?),
                None => None,
            };
            let shown = head.checked_add(u32::try_from(rows.len()).ok()?)?;
            (block.number(index), shown, clip)
        };
        self.divide_last(shown, clip)?;
        Some(match clip {
            Some(_) => Returned::Part,
            None => Returned::Whole { number },
        })
    }

    /// Leaves the newest held line `rows` rows up to `clip`, all of its rows
    /// without one; its body and what it arrived in stay.
    fn divide_last(&mut self, rows: u32, clip: Option<Clip>) -> Option<()> {
        let block = self.blocks.back_mut()?;
        let before = block.rows(block.end - 1);
        block.set_last_rows(rows);
        self.rows = self.rows - u64::from(before) + u64::from(rows);
        self.clip = clip;
        Some(())
    }

    /// The cut that takes the last `need` rows of the newest held line, read
    /// up to its boundary when one stands; the line stays as it is. The rows
    /// are the whole line's, so the last one before the boundary keeps the gap
    /// that the unit after it left.
    pub(super) fn cut_last(&mut self, need: usize) -> Option<Cut> {
        let limit = NonZeroUsize::new(need)?;
        if !self.lay_last() {
            return None;
        }
        let width = self.width;
        let clip = self.clip;
        let Self { blocks, cache, .. } = self;
        let block = blocks.back()?;
        if block.end <= block.front {
            return None;
        }
        let index = block.end - 1;
        let simple = block.simple_max_cells();
        if simple.is_some_and(|max_cells| width >= max_cells as usize) {
            return None;
        }
        let known_rows = if simple.is_some() {
            None
        } else {
            let rows = block.rows(index) as usize;
            if need >= rows {
                return None;
            }
            Some(rows)
        };
        let read = match body::take_block(cache, block) {
            Ok(read) => read,
            Err(_) => return None,
        };
        let view = read.bytes.view();
        let (line, shape) = body::line(block, &view, read.shapes, index);
        let end = clip.map_or(shape.cells(), |clip| clip.k);
        let total_rows = match known_rows {
            Some(rows) => rows,
            None => {
                let rows = count_line(shape, end, Some(&view), index, width) as usize;
                if need >= rows {
                    return None;
                }
                rows
            }
        };
        let skip = u32::try_from(total_rows - need).ok()?;
        let mut rows = Vec::new();
        let mut starts = Vec::new();
        let next = layout_until(
            line,
            LinePrefix::all(shape),
            view.palette(),
            Links::Full,
            RowWindow { width, skip, limit: Some(limit) },
            &mut rows,
            &mut starts,
        );
        if rows.len() != need || next != clip.map(|clip| clip.k) {
            return None;
        }
        let k = starts[0];
        if k == 0 || k >= end {
            return None;
        }
        Some(Cut {
            number: block.number(index),
            rows,
            clip: Clip::new(line, shape, block.arrival(index), k, width)?,
        })
    }

    /// The need of the newest held block while a deferred prefix still has
    /// to be resolved, when its body cannot be read.
    pub(super) fn clip_need(&self) -> Option<Need> {
        self.clip?;
        body::missing(&self.cache, self.blocks.back()?)
    }

    /// Writes a deferred prefix into its line before the store changes the
    /// line's shape, rows, bytes or capacity; a refusal keeps the boundary.
    pub(super) fn resolve_clip(&mut self) -> bool {
        let Some(clip) = self.clip.take() else {
            return true;
        };
        if self.seal_last(clip.k).is_some() {
            true
        } else {
            self.clip = Some(clip);
            false
        }
    }

    fn seal_last(&mut self, k: u32) -> Option<()> {
        let index = self.blocks.back()?.end.checked_sub(1)?;
        let number = self.blocks.back()?.number(index);
        if !body::available(&self.cache, self.blocks.back()?) || !self.lay_last() {
            return None;
        }
        let prefix = {
            let Self { blocks, cache, .. } = self;
            let block = blocks.back()?;
            if matches!(block.source(), Ok(Source::Builder(_))) {
                let bytes = match body::take(cache, block) {
                    Ok(bytes) => bytes,
                    Err(_) => return None,
                };
                let view = bytes.view();
                let (line, shape) = block.line(&view, index);
                let arrival = capped_arrival(shape, line.layout, k, block.arrival(index));
                Some(block.encode_prefix(index, k, arrival)?)
            } else {
                None
            }
        };
        let mut closed_source = None;
        let mut sole_source = false;
        let (removed_rows, removed_arrival) = if prefix.is_some() {
            self.blocks.back_mut()?.drop_back()
        } else {
            let mut source = self.blocks.pop_back()?;
            self.height_changed(self.blocks.len().saturating_sub(1));
            sole_source = self.blocks.is_empty();
            let removed_rows = if source.simple_max_cells().is_some() {
                let Some((_, shapes)) = self.cache.resident(source.made) else {
                    self.blocks.push_back(source);
                    return None;
                };
                let shape = shapes[index];
                u64::from(count_line(
                    shape,
                    shape.cells(),
                    None,
                    index,
                    self.width,
                ))
            } else {
                u64::from(source.rows(index))
            };
            if !self.push_stored(&source, index, number, k) {
                self.blocks.push_back(source);
                return None;
            }
            let (removed_rows, arrival) = source.drop_back_with_rows(
                u32::try_from(removed_rows).expect("line rows fit in u32"),
            );
            closed_source = Some(source);
            (removed_rows, arrival)
        };
        self.rows -= removed_rows;
        self.arrival -= u64::from(removed_arrival);
        self.lines -= 1;
        if let Some(prefix) = prefix {
            self.push_line(Line::Encoded(&prefix), number);
        } else if let Some(source) = closed_source {
            if source.front < source.end {
                let at = self.blocks.len() - 1;
                self.blocks.insert(at, source);
            } else {
                if sole_source
                    && self
                        .trimmed
                        .as_ref()
                        .is_some_and(|trimmed| trimmed.made == source.made)
                {
                    self.rows -= source.rows;
                    self.trimmed = None;
                }
                self.discard(source);
            }
        }
        Some(())
    }
}

pub(super) fn capped_arrival(shape: Shape, layout: &[u8], end: u32, arrival: u32) -> u32 {
    if end < shape.cells() {
        arrival.min(rows_at(
            LinePrefix::new(shape, end),
            layout,
            usize::from(shape.width()),
        ))
    } else {
        arrival
    }
}
