//! What a row read on the screen, kept as a number: whether the row known by
//! the same id reads the same now is told by it, with no copy of its text.

use keepdeck_vt::{Cell, Row};

use crate::domain::links::{address, TooLong};

/// The print of a row's own cells, before anything is laid over them: their
/// text, their widths and which of them a hyperlink is on, and its URI too
/// where the row was read with it. The history's rows are painted from cells
/// that only say there is one. A URI too long to open is told by that alone:
/// a row may be read again without it, and it leads nowhere either way
/// ([`address`]). Colours and styles are no part of it, and
/// neither is whether a blank cell was printed or never written.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RowPrint {
    sum: u64,
    /// The URIs are in it, or there is no link to have one.
    uris: bool,
}

impl RowPrint {
    pub fn of(row: &Row) -> Self {
        let untold = |cell: &Cell| cell.has_hyperlink() && cell.hyperlink().is_none();
        let uris = !row.cells().iter().any(untold);
        Self {
            sum: sum(row, uris),
            uris,
        }
    }

    /// Whether `row`, read with the addresses its links open, reads as the
    /// one this is of, as far as that one was read ([`RowPrint::tells_uris`]).
    pub fn matches(self, row: &Row) -> bool {
        sum(row, self.uris) == self.sum
    }

    /// Whether a match says that its links lead where they did, those that
    /// lead nowhere too.
    pub fn tells_uris(self) -> bool {
        self.uris
    }
}

/// What a word of the sum says, over the 21 bits of a code point.
const WIDE: u32 = 1 << 21;
const TAIL: u32 = 1 << 22;
const LINKED: u32 = 1 << 23;
const JOINED: u32 = 1 << 24;
const URI: u32 = 1 << 25;
const LONG: u32 = 1 << 26;

/// The words of `row`'s cells summed in order: each cell's first code point
/// with its width and its link, then those joined to it, then its URI, or that
/// it opens nothing, when it is not the last one seen.
fn sum(row: &Row, uris: bool) -> u64 {
    let mut sum = Sum::new();
    let mut last = None;
    for cell in row.cells() {
        let flags = cell.flags();
        let mark = |on: bool, mark: u32| if on { mark } else { 0 };
        sum.add(
            u32::from(cell.base())
                | mark(flags.wide_char(), WIDE)
                | mark(flags.wide_char_spacer(), TAIL)
                | mark(cell.has_hyperlink(), LINKED),
        );
        for &joined in cell.joined() {
            sum.add(u32::from(joined) | JOINED);
        }
        let address = address(cell).filter(|_| uris);
        if let Some(leads) = address.filter(|_| address != last) {
            match leads {
                Ok(uri) => uri.bytes().for_each(|byte| sum.add(u32::from(byte) | URI)),
                Err(TooLong) => sum.add(LONG),
            }
            last = address;
        }
    }
    sum.0
}

/// FNV-1a 64, a word at a time.
struct Sum(u64);

impl Sum {
    fn new() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }

    fn add(&mut self, word: u32) {
        self.0 = (self.0 ^ u64::from(word)).wrapping_mul(0x0100_0000_01b3);
    }
}
