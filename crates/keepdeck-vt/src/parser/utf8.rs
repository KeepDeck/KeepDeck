//! UTF-8 to code points, as xterm decodes its input (`Utf8ToUtf32.decode`,
//! `common/input/TextDecoder.ts`): a malformed sequence is dropped and nothing
//! becomes U+FFFD.
//!
//! - A byte that cannot start a sequence is dropped.
//! - A lead followed by a byte that does not continue it drops the lead and
//!   reads that byte afresh.
//! - Overlong forms, surrogates, code points above U+10FFFF and U+FEFF are
//!   dropped with their continuation bytes.
//! - A sequence cut by the end of a chunk waits for the next one.
//!
//! One difference: xterm counts the continuation bytes it holds across chunks
//! by their value, so a held `0x80` ends the count and the sequence decodes
//! wrong (`E2 80 | A6` loses the "…"). They are counted here by number.

#[cfg(test)]
mod tests;

/// The decoder's state between bytes, and so between chunks.
#[derive(Debug, Default)]
pub(crate) struct Utf8 {
    /// The code point's bits read so far.
    code: u32,
    /// The continuation bytes still owed; 0 when no sequence is open.
    owed: u8,
    /// The sequence's length in bytes, which says what it may encode.
    len: u8,
}

impl Utf8 {
    /// Takes one byte; returns the code point it completes, if any.
    pub(crate) fn push(&mut self, byte: u8) -> Option<char> {
        if self.owed > 0 {
            if byte & 0xC0 == 0x80 {
                self.code = self.code << 6 | u32::from(byte & 0x3F);
                self.owed -= 1;
                return if self.owed == 0 { self.finish() } else { None };
            }
            // Not a continuation: the open sequence is dropped and this byte
            // starts afresh.
            self.owed = 0;
        }
        match byte {
            0x00..=0x7F => Some(char::from(byte)),
            0xC0..=0xDF => self.open(byte & 0x1F, 2),
            0xE0..=0xEF => self.open(byte & 0x0F, 3),
            0xF0..=0xF7 => self.open(byte & 0x07, 4),
            // A continuation byte with no lead, or no lead at all.
            _ => None,
        }
    }

    /// Whether no sequence is open: the next byte starts afresh.
    pub(crate) fn is_idle(&self) -> bool {
        self.owed == 0
    }

    fn open(&mut self, bits: u8, len: u8) -> Option<char> {
        self.code = u32::from(bits);
        self.len = len;
        self.owed = len - 1;
        None
    }

    /// The code point of a complete sequence, unless its length may not
    /// encode it.
    fn finish(&self) -> Option<char> {
        let code = self.code;
        let legal = match self.len {
            2 => code >= 0x80,
            3 => code >= 0x800 && !(0xD800..=0xDFFF).contains(&code) && code != 0xFEFF,
            _ => (0x1_0000..=0x10_FFFF).contains(&code),
        };
        if legal {
            char::from_u32(code)
        } else {
            None
        }
    }
}
