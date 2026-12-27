use super::super::numbers::{read_varint, NumberError};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RunsError {
    Truncated,
    Overflow,
    ZeroLength,
    PastCells,
    MissingStyle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Run {
    start: u32,
    end: u32,
    id: u32,
}

fn number(bytes: &[u8], at: &mut usize) -> Result<u64, RunsError> {
    read_varint(bytes, at).map_err(|error| match error {
        NumberError::Truncated => RunsError::Truncated,
        NumberError::Overflow => RunsError::Overflow,
    })
}

fn next_run(bytes: &[u8], at: &mut usize, previous_end: u32) -> Result<Option<Run>, RunsError> {
    if *at == bytes.len() {
        return Ok(None);
    }
    let gap = u32::try_from(number(bytes, at)?).map_err(|_| RunsError::Overflow)?;
    let start = previous_end.checked_add(gap).ok_or(RunsError::Overflow)?;
    let len = number(bytes, at)?;
    if len == 0 {
        return Err(RunsError::ZeroLength);
    }
    let len = u32::try_from(len).map_err(|_| RunsError::Overflow)?;
    let end = start.checked_add(len).ok_or(RunsError::Overflow)?;
    let id = u32::try_from(number(bytes, at)?).map_err(|_| RunsError::Overflow)?;
    Ok(Some(Run { start, end, id }))
}

pub(crate) fn check_runs(bytes: &[u8], cells: u32, styles: usize) -> Result<(), RunsError> {
    let mut at = 0;
    let mut previous_end = 0;
    loop {
        let Some(run) = next_run(bytes, &mut at, previous_end)? else {
            return Ok(());
        };
        if run.end > cells {
            return Err(RunsError::PastCells);
        }
        let id = usize::try_from(run.id).map_err(|_| RunsError::Overflow)?;
        if id >= styles {
            return Err(RunsError::MissingStyle);
        }
        previous_end = run.end;
    }
}

pub(super) struct Runs<'a> {
    bytes: &'a [u8],
    pos: usize,
    start: u32,
    end: u32,
    id: u32,
}

impl<'a> Runs<'a> {
    pub(super) fn new(bytes: &'a [u8]) -> Self {
        let mut runs = Self {
            bytes,
            pos: 0,
            start: 0,
            end: 0,
            id: 0,
        };
        runs.advance();
        runs
    }

    fn advance(&mut self) {
        match next_run(self.bytes, &mut self.pos, self.end)
            .expect("a verified run triple is whole and fits u32")
        {
            Some(run) => {
                self.start = run.start;
                self.end = run.end;
                self.id = run.id;
            }
            None => (self.start, self.end) = (u32::MAX, u32::MAX),
        }
    }

    /// The style id of cell `at`, `None` for the default; `at` never goes
    /// back.
    pub(super) fn at(&mut self, at: u32) -> Option<u32> {
        while at >= self.end && self.end != u32::MAX {
            self.advance();
        }
        (at >= self.start && at < self.end).then_some(self.id)
    }
}

#[cfg(test)]
mod tests;
