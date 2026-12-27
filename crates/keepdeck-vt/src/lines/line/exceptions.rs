use super::super::numbers::{read_varint, NumberError};

pub(super) const EMPTY_RUN: u8 = 0;
pub(super) const CLUSTER: u8 = 1;
pub(super) const UNIT: u8 = 2;
pub(super) const GAP: u8 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ExceptionError {
    Truncated,
    UnknownKind,
    Narrowing,
    Overflow,
}

/// One entry of a line's layout: its offset, its kind and its values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Exception {
    pub(super) at: u32,
    pub(super) kind: u8,
    pub(super) value: u32,
    pub(super) style: u32,
}

/// A line's layout entries, in order.
pub(super) struct Exceptions<'a> {
    bytes: &'a [u8],
    pos: usize,
    at: u32,
}

impl<'a> Exceptions<'a> {
    pub(super) fn new(bytes: &'a [u8]) -> Self {
        Self {
            bytes,
            pos: 0,
            at: 0,
        }
    }

    pub(super) fn try_next(&mut self) -> Result<Option<Exception>, ExceptionError> {
        if self.pos == self.bytes.len() {
            return Ok(None);
        }
        let mut pos = self.pos;
        let delta = number(self.bytes, &mut pos)?;
        let delta = u32::try_from(delta).map_err(|_| ExceptionError::Narrowing)?;
        let at = self.at.checked_add(delta).ok_or(ExceptionError::Overflow)?;
        let kind = *self.bytes.get(pos).ok_or(ExceptionError::Truncated)?;
        if !matches!(kind, EMPTY_RUN | CLUSTER | UNIT | GAP) {
            return Err(ExceptionError::UnknownKind);
        }
        pos += 1;
        let value = number(self.bytes, &mut pos)?;
        let value = u32::try_from(value).map_err(|_| ExceptionError::Narrowing)?;
        let style = if kind == GAP {
            let style = number(self.bytes, &mut pos)?;
            u32::try_from(style).map_err(|_| ExceptionError::Narrowing)?
        } else {
            0
        };
        self.pos = pos;
        self.at = at;
        Ok(Some(Exception {
            at,
            kind,
            value,
            style,
        }))
    }
}

fn number(bytes: &[u8], pos: &mut usize) -> Result<u64, ExceptionError> {
    read_varint(bytes, pos).map_err(|error| match error {
        NumberError::Truncated => ExceptionError::Truncated,
        NumberError::Overflow => ExceptionError::Overflow,
    })
}

impl Iterator for Exceptions<'_> {
    type Item = Exception;

    fn next(&mut self) -> Option<Exception> {
        self.try_next()
            .expect("a verified layout entry is whole and valid")
    }
}

#[cfg(test)]
mod tests;
