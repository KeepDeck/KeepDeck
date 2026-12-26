use std::ops::Range;

use super::super::block::Block;
use super::{clipped_end, shown, LineStore, ProtectedTail, Reserve, WindowOutcome};

enum ReleaseRefusal {
    Pending,
    Missing,
    Inconsistent,
    ReadActive,
    SpillActive,
    Window,
    Keep,
    Clip,
}

struct ReleaseCheck {
    made: u64,
    /// The most cells a held line has, when the lines' forms may go too.
    geometry: Option<u32>,
    has_packed_body: bool,
    has_lines_geometry: bool,
}

impl LineStore {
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
            check.geometry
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
                    self.resident.remove(&block.key());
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
        let mut geometry = Some(0u32);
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
            if let Some(max_cells) = geometry {
                geometry = geometry_ready(block).map(|block_max| max_cells.max(block_max));
            }
        }
        let Some((made, _)) = identity else {
            return Err(ReleaseRefusal::Missing);
        };
        let geometry = geometry
            .filter(|&max_cells| usize::try_from(max_cells).is_ok_and(|cells| cells <= self.width));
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
fn geometry_ready(block: &Block) -> Option<u32> {
    if !block.arrival_is_ones() {
        return None;
    }
    if block.has_units() {
        return None;
    }
    if let Some(simple_max) = block.simple_max_cells() {
        return Some(simple_max);
    }
    let mut max_cells = 0u32;
    for index in block.front..block.end {
        if block.rows(index) != 1 {
            return None;
        }
        max_cells = max_cells.max(block.shape(index).cells());
    }
    Some(max_cells)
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
