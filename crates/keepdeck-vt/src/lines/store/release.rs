use std::ops::Range;

use super::super::block::Block;
use super::super::LineNo;
use super::spill::{keep_boundary, KeepBoundary};
use super::{clipped_end, shown, LineStore, ProtectedTail, Reserve, WindowOutcome};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ReleaseReady {
    pub(crate) made: u64,
    pub(crate) max_cells: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ReleaseRefusal {
    Pending,
    Missing,
    Inconsistent,
    ReadActive,
    SpillActive,
    Window,
    Keep,
    Clip,
    Arrival,
    Unit,
    Body,
    Rows,
    Width,
}

struct ReleaseCheck {
    made: u64,
    geometry: Result<u32, ReleaseRefusal>,
    has_packed_body: bool,
    has_lines_geometry: bool,
}

impl LineStore {
    #[allow(dead_code)]
    pub(super) fn release_body(
        &mut self,
        reserve: Reserve,
        keep: usize,
    ) -> Result<ReleaseReady, ReleaseRefusal> {
        let ready = self.check_release(reserve, keep)?;
        if !self.release_bodies(reserve, ready.made) {
            return Err(ReleaseRefusal::Missing);
        }
        Ok(ready)
    }

    fn release_bodies(&mut self, reserve: Reserve, made: u64) -> bool {
        let mut released = false;
        for block in &mut self.blocks {
            if block.release_body(reserve) {
                released = true;
            }
        }
        if released {
            self.cache.forget(made);
        }
        released
    }

    /// Frees the packed body of the record written as `reserve`, in every
    /// fragment of it at once, and its lines' forms too when no fragment
    /// needs them to tell its rows (`geometry_ready`).
    pub(super) fn release_recorded(
        &mut self,
        reserve: Reserve,
        protected: ProtectedTail,
    ) -> WindowOutcome {
        self.release_recorded_in(reserve, 0..self.blocks.len(), protected)
    }

    /// The same, the record's fragments looked for among the blocks `span`
    /// alone, which must hold every one of them: each is checked before any
    /// changes, and the blocks of others between them are passed over.
    pub(super) fn release_recorded_in(
        &mut self,
        reserve: Reserve,
        span: Range<usize>,
        protected: ProtectedTail,
    ) -> WindowOutcome {
        let check = match self.release_check(reserve, span.clone(), protected) {
            Ok(check) => check,
            Err(refusal) => return release_outcome(refusal),
        };
        let packed_work = check.has_packed_body;
        let cache_work = self.cache.get(check.made).is_some();
        let geometry_max = if check.has_lines_geometry {
            check.geometry.ok()
        } else {
            None
        };
        let geometry_work = geometry_max.is_some();
        if !packed_work && !cache_work && !geometry_work {
            return WindowOutcome::Stale;
        }
        if packed_work || geometry_work {
            for block in self.blocks.range_mut(span) {
                if block.recorded_descriptor(reserve).is_none() {
                    continue;
                }
                if packed_work {
                    let released = block.release_body(reserve);
                    debug_assert!(
                        released,
                        "release safety checked every recorded fragment"
                    );
                }
                if let Some(max_cells) = geometry_max {
                    let converted = block.release_geometry(reserve, max_cells);
                    debug_assert!(
                        converted,
                        "release safety checked every recorded fragment"
                    );
                }
            }
        }
        if packed_work || cache_work {
            self.cache.forget(check.made);
        }
        WindowOutcome::Applied
    }

    #[allow(dead_code)]
    pub(super) fn release_geometry(
        &mut self,
        reserve: Reserve,
        keep: usize,
    ) -> Result<ReleaseReady, ReleaseRefusal> {
        let ready = self.check_release(reserve, keep)?;
        let mut matched = false;
        for block in &self.blocks {
            if block.recorded_descriptor(reserve).is_some() {
                matched = true;
                if !block.body_released() {
                    return Err(ReleaseRefusal::Body);
                }
            }
        }
        if !matched {
            return Err(ReleaseRefusal::Missing);
        }
        for block in &mut self.blocks {
            if block.recorded_descriptor(reserve).is_some()
                && !block.release_geometry(reserve, ready.max_cells)
            {
                return Err(ReleaseRefusal::Inconsistent);
            }
        }
        Ok(ready)
    }

    pub(crate) fn check_release(
        &self,
        reserve: Reserve,
        keep: usize,
    ) -> Result<ReleaseReady, ReleaseRefusal> {
        self.check_release_protected(reserve, self.keep_tail(keep))
    }

    fn keep_tail(&self, keep: usize) -> ProtectedTail {
        match keep_boundary(self, keep) {
            KeepBoundary::Closed => ProtectedTail::Between {
                first: self.first().map(LineNo),
            },
            KeepBoundary::All => ProtectedTail::Between { first: None },
            KeepBoundary::Before(boundary) => ProtectedTail::Between {
                first: Some(LineNo(boundary)),
            },
        }
    }

    fn check_release_protected(
        &self,
        reserve: Reserve,
        protected: ProtectedTail,
    ) -> Result<ReleaseReady, ReleaseRefusal> {
        let check = self.release_check(reserve, 0..self.blocks.len(), protected)?;
        let max_cells = check.geometry?;
        Ok(ReleaseReady {
            made: check.made,
            max_cells,
        })
    }

    /// Whether the record written as `reserve`, its fragments among the
    /// blocks `span`, may let go of its body, and what that takes.
    fn release_check(
        &self,
        reserve: Reserve,
        span: Range<usize>,
        protected: ProtectedTail,
    ) -> Result<ReleaseCheck, ReleaseRefusal> {
        if self.pending.is_some() {
            return Err(ReleaseRefusal::Pending);
        }
        let mut identity = None;
        let mut geometry = Ok(0u32);
        let mut has_packed_body = false;
        let mut has_lines_geometry = false;
        for block in self.blocks.range(span) {
            let Some(descriptor) = block.recorded_descriptor(reserve) else {
                continue;
            };
            let current = (block.made, descriptor);
            if identity.is_some_and(|expected| expected != current) {
                return Err(ReleaseRefusal::Inconsistent);
            }
            identity = Some(current);
            if self
                .spill
                .as_ref()
                .is_some_and(|spill| spill.is_on(block.made, reserve))
            {
                return Err(ReleaseRefusal::SpillActive);
            }
            if self
                .read
                .as_ref()
                .is_some_and(|read| read.is_on(block.made, reserve))
            {
                return Err(ReleaseRefusal::ReadActive);
            }
            if protected
                .first()
                .is_some_and(|first| block.end_number() > first.0)
            {
                return Err(ReleaseRefusal::Keep);
            }
            if shown(block, &self.windows) {
                return Err(ReleaseRefusal::Window);
            }
            if clipped_end(self.clip, &self.blocks, block, block.end - 1).is_some() {
                return Err(ReleaseRefusal::Clip);
            }
            has_packed_body |= !block.body_released();
            has_lines_geometry |= block.simple_max_cells().is_none();
            if let Ok(max_cells) = geometry {
                geometry = match geometry_ready(block) {
                    Ok(block_max) => Ok(max_cells.max(block_max)),
                    Err(refusal) => Err(refusal),
                };
            }
        }
        let Some((made, _)) = identity else {
            return Err(ReleaseRefusal::Missing);
        };
        let geometry = match geometry {
            Ok(max_cells) => match usize::try_from(max_cells) {
                Ok(cells) if cells <= self.width => Ok(max_cells),
                _ => Err(ReleaseRefusal::Width),
            },
            Err(refusal) => Err(refusal),
        };
        Ok(ReleaseCheck {
            made,
            geometry,
            has_packed_body,
            has_lines_geometry,
        })
    }
}

/// The most cells a held line of `block` has, when the lines' forms may go
/// from memory. With a unit they stay, as no count of cells tells its rows;
/// the body goes without them.
fn geometry_ready(block: &Block) -> Result<u32, ReleaseRefusal> {
    if !block.arrival_is_ones() {
        return Err(ReleaseRefusal::Arrival);
    }
    if block.has_units() {
        return Err(ReleaseRefusal::Unit);
    }
    if let Some(simple_max) = block.simple_max_cells() {
        return Ok(simple_max);
    }
    let mut max_cells = 0u32;
    for index in block.front..block.end {
        if block.rows(index) != 1 {
            return Err(ReleaseRefusal::Rows);
        }
        max_cells = max_cells.max(block.shape(index).cells());
    }
    Ok(max_cells)
}

fn release_outcome(refusal: ReleaseRefusal) -> WindowOutcome {
    match refusal {
        ReleaseRefusal::Missing | ReleaseRefusal::Inconsistent | ReleaseRefusal::Keep => {
            WindowOutcome::Stale
        }
        _ => WindowOutcome::Deferred,
    }
}

#[cfg(test)]
pub(super) mod protected_geometry_tests;
#[cfg(test)]
pub(super) mod tests;
