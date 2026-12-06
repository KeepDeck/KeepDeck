//! The program's bytes to actions, as xterm 5.5 reads them: UTF-8 is decoded
//! first (`utf8`), then each code point goes through xterm's VT500 transition
//! table (`table`), and the actions come out one to one with xterm's parser
//! actions (`common/parser/EscapeSequenceParser.ts`).
//!
//! What xterm reads ahead in one go comes out as one action here too: a run of
//! printable code points is one `Print`. A run also ends where a chunk of
//! input ends, as xterm's does. No DCS sequence is handled yet, so a DCS's data
//! is read and dropped.

mod params;
mod table;
mod utf8;

#[cfg(test)]
mod tests;

pub(crate) use params::Params;
use utf8::Utf8;

/// The longest OSC payload xterm collects, in UTF-16 units: past it the OSC is
/// dropped whole (`PAYLOAD_LIMIT`, `common/parser/Constants.ts`).
const OSC_PAYLOAD_LIMIT: usize = 10_000_000;

/// The OSC ids whose payload is collected: the ones keepdeck-vt handles. Any
/// other OSC is read to its end and dropped, as xterm drops an OSC no handler
/// is registered for.
const COLLECTED_OSC: &[u32] = &[0, 1, 2, 4, 7, 8, 10, 11, 12, 52, 104, 110, 111, 112, 133];

/// What the parser asks of the screen.
#[derive(Debug)]
pub(crate) enum Action<'a> {
    /// A run of printable code points.
    Print(&'a [char]),
    /// A C0 or C1 control, whether the screen handles it or not.
    Execute(char),
    /// A CSI sequence: `ident` is its prefix and intermediates, then its
    /// final, a byte each (xterm's `collect << 8 | final`).
    Csi { ident: u32, params: &'a Params },
    /// An ESC sequence: its intermediates, then its final.
    Esc { ident: u32 },
    /// A DCS sequence ends.
    DcsUnhook,
    /// An OSC sequence ends; `Some` when it is one of the collected ids, was
    /// not aborted and stayed within the payload limit.
    OscEnd(Option<Osc<'a>>),
}

/// A complete OSC: `OSC id ; data`.
#[derive(Debug)]
pub(crate) struct Osc<'a> {
    pub(crate) id: u32,
    pub(crate) data: &'a str,
}

/// `ident` of a CSI, ESC or DCS sequence with these intermediates (a prefix
/// first) and this final.
pub(crate) const fn ident(intermediates: &[u8], last: u8) -> u32 {
    let mut ident = 0u32;
    let mut i = 0;
    while i < intermediates.len() {
        ident = ident << 8 | intermediates[i] as u32;
        i += 1;
    }
    ident << 8 | last as u32
}

pub(crate) struct Parser {
    utf8: Utf8,
    state: u8,
    params: Params,
    collect: u32,
    osc: OscCollector,
    /// The print run being read.
    print: Vec<char>,
}

impl Parser {
    pub(crate) fn new() -> Self {
        let mut params = Params::new();
        params.add_param(0);
        Self {
            utf8: Utf8::default(),
            state: table::GROUND,
            params,
            collect: 0,
            osc: OscCollector::default(),
            print: Vec::new(),
        }
    }

    /// Reads `bytes`, handing each action to `apply` in order.
    pub(crate) fn advance(&mut self, bytes: &[u8], mut apply: impl FnMut(Action<'_>)) {
        for &byte in bytes {
            if let Some(c) = self.utf8.push(byte) {
                self.code_point(c, &mut apply);
            }
        }
        self.end_runs(&mut apply);
    }

    fn end_runs(&mut self, apply: &mut impl FnMut(Action<'_>)) {
        if !self.print.is_empty() {
            apply(Action::Print(&self.print));
            self.print.clear();
        }
    }

    fn code_point(&mut self, c: char, apply: &mut impl FnMut(Action<'_>)) {
        let code = u32::from(c);
        // xterm's read-ahead: a print run takes everything from a space up but
        // DEL and the C1 controls.
        if !self.print.is_empty() {
            if code >= 0x20 && !(0x7F..0xA0).contains(&code) {
                self.print.push(c);
                return;
            }
            self.end_runs(apply);
        }

        let transition = table::transition(self.state, code);
        let mut next = transition & 0x0F;
        match transition >> 4 {
            table::PRINT => self.print.push(c),
            table::EXECUTE => apply(Action::Execute(c)),
            table::CSI_DISPATCH => apply(Action::Csi {
                ident: self.collect << 8 | code,
                params: &self.params,
            }),
            table::PARAM => match code {
                0x3B => self.params.add_param(0),
                0x3A => self.params.add_sub_param(-1),
                _ => self.params.add_digit(code as i32 - 0x30),
            },
            table::COLLECT => self.collect = self.collect << 8 | code,
            table::ESC_DISPATCH => apply(Action::Esc {
                ident: self.collect << 8 | code,
            }),
            table::CLEAR => self.clear(),
            table::DCS_UNHOOK => {
                apply(Action::DcsUnhook);
                if code == 0x1B {
                    next |= table::ESCAPE;
                }
                self.clear();
            }
            table::OSC_START => self.osc.start(),
            table::OSC_PUT => self.osc.put(c),
            table::OSC_END => {
                apply(Action::OscEnd(self.osc.end(code != 0x18 && code != 0x1A)));
                if code == 0x1B {
                    next |= table::ESCAPE;
                }
                self.clear();
            }
            // IGNORE, and ERROR: xterm's error handler changes nothing.
            _ => {}
        }
        self.state = next;
    }

    fn clear(&mut self) {
        self.params.reset();
        self.params.add_param(0);
        self.collect = 0;
    }
}

/// xterm's `OscParser` with an `OscHandler` on each collected id.
#[derive(Debug, Default)]
struct OscCollector {
    phase: OscPhase,
    /// The id's digits so far; `None` before the first (xterm's -1).
    id: Option<u32>,
    /// Whether the payload is kept: the id is a collected one.
    collecting: bool,
    data: String,
    /// `data`'s length in UTF-16 units, as xterm measures its string.
    units: usize,
    over_limit: bool,
}

#[derive(Debug, Default, PartialEq, Eq)]
enum OscPhase {
    #[default]
    Start,
    Id,
    Payload,
    Abort,
}

impl OscCollector {
    fn start(&mut self) {
        self.phase = OscPhase::Id;
        self.id = None;
        self.collecting = false;
        self.data.clear();
        self.units = 0;
        self.over_limit = false;
    }

    fn put(&mut self, c: char) {
        match self.phase {
            OscPhase::Id => match c {
                ';' => {
                    self.phase = OscPhase::Payload;
                    self.collecting = self.collects();
                }
                '0'..='9' => {
                    let digit = u32::from(c) - u32::from('0');
                    let id = self.id.unwrap_or(0);
                    self.id = Some(id.saturating_mul(10).saturating_add(digit));
                }
                _ => self.phase = OscPhase::Abort,
            },
            OscPhase::Payload if self.collecting && !self.over_limit => {
                self.data.push(c);
                self.units += c.len_utf16();
                if self.units > OSC_PAYLOAD_LIMIT {
                    self.data = String::new();
                    self.over_limit = true;
                }
            }
            _ => {}
        }
    }

    fn collects(&self) -> bool {
        self.id.is_some_and(|id| COLLECTED_OSC.contains(&id))
    }

    /// The OSC, if it is to be applied. One that ends before its `;` is
    /// applied with no data.
    fn end(&mut self, success: bool) -> Option<Osc<'_>> {
        let complete = match std::mem::take(&mut self.phase) {
            OscPhase::Id => self.collects(),
            OscPhase::Payload => self.collecting && !self.over_limit,
            OscPhase::Start | OscPhase::Abort => false,
        };
        let id = self.id?;
        (complete && success).then_some(Osc {
            id,
            data: &self.data,
        })
    }
}
