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

    pub(super) fn release_recorded(
        &mut self,
        reserve: Reserve,
        protected: ProtectedTail,
    ) -> WindowOutcome {
        let ready = match self.check_release_protected(reserve, protected) {
            Ok(ready) => ready,
            Err(refusal) => return release_outcome(refusal),
        };
        let released_body = self
            .blocks
            .iter()
            .filter(|block| block.recorded_descriptor(reserve).is_some())
            .any(|block| !block.body_released());
        let released_geometry = self
            .blocks
            .iter()
            .filter(|block| block.recorded_descriptor(reserve).is_some())
            .any(|block| block.simple_max_cells().is_none());
        if !released_body
            && !released_geometry
            && self.cache.get(ready.made).is_none()
        {
            return WindowOutcome::Stale;
        }
        if !self.release_bodies(reserve, ready.made) {
            return WindowOutcome::Stale;
        }
        for block in &mut self.blocks {
            if block.recorded_descriptor(reserve).is_some() {
                let converted = block.release_geometry(reserve, ready.max_cells);
                debug_assert!(
                    converted,
                    "release readiness checked every recorded fragment"
                );
            }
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
        if self.pending.is_some() {
            return Err(ReleaseRefusal::Pending);
        }
        let mut identity = None;
        let mut max_cells = 0u32;
        for block in &self.blocks {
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
            if !block.arrival_is_ones() {
                return Err(ReleaseRefusal::Arrival);
            }
            if block.has_units() {
                return Err(ReleaseRefusal::Unit);
            }
            if let Some(simple_max) = block.simple_max_cells() {
                max_cells = max_cells.max(simple_max);
                continue;
            }
            for index in block.front..block.end {
                if block.rows(index) != 1 {
                    return Err(ReleaseRefusal::Rows);
                }
                max_cells = max_cells.max(block.shape(index).cells());
            }
        }
        let Some((made, _)) = identity else {
            return Err(ReleaseRefusal::Missing);
        };
        let max_cells_usize = usize::try_from(max_cells).map_err(|_| ReleaseRefusal::Width)?;
        if max_cells_usize > self.width {
            return Err(ReleaseRefusal::Width);
        }
        Ok(ReleaseReady { made, max_cells })
    }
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
