//! Taking only the tail of the newest held line when a resize needs fewer
//! rows than that line has at the store's width.

use super::super::block::count_line;
use super::super::line::{layout, rows_at, LinePrefix, LineText, Shape};
use super::super::pack::Source;
use super::{body, Clip, Line, LineStore, Need, Pulled};
use crate::Row;

pub(super) struct Cut {
    pub(super) number: u64,
    pub(super) k: u32,
    pub(super) rows: Vec<Row>,
    pub(super) free: Option<u32>,
}

impl LineStore {
    /// Takes only the last `need` rows of the newest held line when it is
    /// taller at the store's width and the cut starts a whole item; replaces
    /// that line with its prefix under the same number and returns the tail
    /// as a new line after it. A plain line whose prefix keeps its arrival
    /// contribution holds its original source until the store changes it.
    /// Invalid cuts fall back to `pull`.
    pub(crate) fn split_last(&mut self, need: usize) -> Option<Pulled> {
        if !self.resolve_clip() {
            return None;
        }
        let cut = self.cut_last(need)?;
        self.pack_next = None;
        let own_source = self
            .blocks
            .back()
            .is_some_and(|block| block.source().is_ok());
        if let Some(free) = cut.free.filter(|_| own_source) {
            let tail = u32::try_from(cut.rows.len()).ok()?;
            let block = self.blocks.back()?;
            let index = block.end.checked_sub(1)?;
            let before = block.rows(index);
            let after = before.checked_sub(tail)?;
            if self.rows < u64::from(tail) {
                return None;
            }
            let block = self.blocks.back_mut()?;
            block.set_last_rows(after);
            self.rows -= u64::from(tail);
            self.clip = Some(Clip { k: cut.k, free });
        } else {
            self.seal_last(cut.k)?;
        }
        Some(Pulled {
            number: cut.number + 1,
            rows: cut.rows,
            arrival: None,
        })
    }

    pub(super) fn cut_last(&mut self, need: usize) -> Option<Cut> {
        if need == 0 || !self.lay_last() {
            return None;
        }
        let width = self.width;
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
        let total_rows = match known_rows {
            Some(rows) => rows,
            None => {
                let rows = count_line(shape, shape.cells(), Some(&view), index, width) as usize;
                if need >= rows {
                    return None;
                }
                rows
            }
        };
        let skip = u32::try_from(total_rows - need).ok()?;
        let mut rows = Vec::new();
        let mut starts = Vec::new();
        layout(
            line,
            LinePrefix::all(shape),
            view.palette(),
            width,
            skip,
            &mut rows,
            &mut starts,
        );
        if rows.len() != need || starts.is_empty() {
            return None;
        }
        let k = starts[0];
        let cells = shape.cells();
        if k == 0 || k >= cells {
            return None;
        }
        let text = LineText::new(line, LinePrefix::all(shape));
        let series = text.boundary(k)?;
        let arrival = block.arrival(index);
        let max_free = u32::try_from(width).unwrap_or(u32::MAX);
        let free = (!shape.has_unit() && capped_arrival(shape, &[], k, arrival) == arrival)
            .then_some(series.min(max_free));
        Some(Cut {
            number: block.number(index),
            k,
            rows,
            free,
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
        self.pack_next = None;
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
