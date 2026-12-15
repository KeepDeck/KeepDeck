//! The program's bytes to actions, as xterm 5.5 reads them: UTF-8 is decoded
//! first (`utf8`), then each code point goes through xterm's VT500 transition
//! table (`table`), and the actions come out one to one with xterm's parser
//! actions (`common/parser/EscapeSequenceParser.ts`).
//!
//! What xterm reads ahead in one go comes out as one action here too: a run of
//! printable code points is one `Print`. A run also ends where a chunk of
//! input ends, as xterm's does. A run of printable ASCII bytes read while no
//! UTF-8 sequence is open is one `PrintAscii` instead, its bytes neither
//! decoded nor looked up one by one. The data of an OSC or a DCS is collected only
//! for the sequences keepdeck-vt handles; any other is read and dropped.

mod params;
mod table;
mod utf8;

#[cfg(test)]
mod tests;

pub(crate) use params::Params;
use utf8::Utf8;

/// The longest OSC or DCS payload xterm collects, in UTF-16 units: past it
/// the sequence is dropped whole (`PAYLOAD_LIMIT`, `common/parser/Constants.ts`).
const PAYLOAD_LIMIT: usize = 10_000_000;

/// The most a string sequence's buffer keeps allocated once its sequence is
/// over; a larger one is freed, as xterm drops its string at every end
/// (`OscParser.end`: `this._data = ''`).
const KEPT_CAPACITY: usize = 64 * 1024;

/// The OSC sequences keepdeck-vt handles, by id: only their payload is
/// collected, and the emulator handles each. Any other OSC is read to its end
/// and dropped, as xterm drops an OSC no handler is registered for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OscId {
    TitleAndIconName = 0,
    IconName = 1,
    Title = 2,
    IndexedColor = 4,
    Cwd = 7,
    Hyperlink = 8,
    Foreground = 10,
    Background = 11,
    Cursor = 12,
    Clipboard = 52,
    RestoreIndexed = 104,
    RestoreForeground = 110,
    RestoreBackground = 111,
    RestoreCursor = 112,
    Prompt = 133,
    ProgramStatus = 7501,
}

impl OscId {
    fn from_number(id: u32) -> Option<Self> {
        Some(match id {
            0 => Self::TitleAndIconName,
            1 => Self::IconName,
            2 => Self::Title,
            4 => Self::IndexedColor,
            7 => Self::Cwd,
            8 => Self::Hyperlink,
            10 => Self::Foreground,
            11 => Self::Background,
            12 => Self::Cursor,
            52 => Self::Clipboard,
            104 => Self::RestoreIndexed,
            110 => Self::RestoreForeground,
            111 => Self::RestoreBackground,
            112 => Self::RestoreCursor,
            133 => Self::Prompt,
            7501 => Self::ProgramStatus,
            _ => return None,
        })
    }
}

/// The DCS sequences keepdeck-vt handles: DECRQSS (`DCS $ q`), the one xterm
/// registers. Any other DCS is read to its end and dropped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DcsId {
    Decrqss,
}

impl DcsId {
    fn from_ident(sequence: u32) -> Option<Self> {
        const DECRQSS: u32 = ident(b"$", b'q');
        match sequence {
            DECRQSS => Some(Self::Decrqss),
            _ => None,
        }
    }
}

/// Whether the parser reads on after an action: the caller stops it right
/// after the action's last byte.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Flow {
    Continue,
    Stop,
}

/// What the parser asks of the screen.
#[derive(Debug)]
pub(crate) enum Action<'a> {
    /// A run of printable code points.
    Print(&'a [char]),
    /// A run of printable ASCII bytes, 0x20–0x7E.
    PrintAscii(&'a [u8]),
    /// A C0 or C1 control, whether the screen handles it or not.
    Execute(char),
    /// A CSI sequence: `ident` is its prefix and intermediates, then its
    /// final, a byte each (xterm's `collect << 8 | final`).
    Csi { ident: u32, params: &'a Params },
    /// An ESC sequence: its intermediates, then its final.
    Esc { ident: u32 },
    /// A DCS sequence ends; `Some` when it is a collected one, ended by ST
    /// and stayed within the payload limit.
    DcsUnhook(Option<Dcs<'a>>),
    /// An OSC sequence ends; `Some` when it is one of the collected ids, was
    /// not aborted and stayed within the payload limit.
    OscEnd(Option<Osc<'a>>),
}

/// A complete OSC: `OSC id ; data`.
#[derive(Debug)]
pub(crate) struct Osc<'a> {
    pub(crate) id: OscId,
    pub(crate) data: &'a str,
    pub(crate) bell: bool,
}

/// A complete DCS: which it is and its data.
#[derive(Debug)]
pub(crate) struct Dcs<'a> {
    pub(crate) id: DcsId,
    pub(crate) data: &'a str,
}

fn is_printable_ascii(byte: u8) -> bool {
    (0x20..0x7F).contains(&byte)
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
    dcs: DcsCollector,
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
            dcs: DcsCollector::default(),
            print: Vec::new(),
        }
    }

    /// Reads `bytes`, handing each action to `apply` in order, until `apply`
    /// stops it. Returns how many bytes it read: all of them, or those up to
    /// the last byte of the action that stopped it.
    pub(crate) fn advance(
        &mut self,
        bytes: &[u8],
        mut apply: impl FnMut(Action<'_>) -> Flow,
    ) -> usize {
        let mut at = 0;
        while let Some(&byte) = bytes.get(at) {
            // In ground, with no UTF-8 sequence open, printable ASCII is read
            // as a run. A byte after a partial sequence goes through the
            // decoder, which drops the sequence.
            if self.state == table::GROUND && self.utf8.is_idle() && is_printable_ascii(byte) {
                let len = bytes[at..]
                    .iter()
                    .position(|&byte| !is_printable_ascii(byte))
                    .unwrap_or(bytes.len() - at);
                self.end_runs(&mut apply);
                // A print never stops the parser.
                let _ = apply(Action::PrintAscii(&bytes[at..at + len]));
                at += len;
                continue;
            }
            at += 1;
            if let Some(c) = self.utf8.push(byte) {
                if self.code_point(c, &mut apply) == Flow::Stop {
                    return at;
                }
            }
        }
        self.end_runs(&mut apply);
        bytes.len()
    }

    fn end_runs(&mut self, apply: &mut impl FnMut(Action<'_>) -> Flow) {
        if !self.print.is_empty() {
            // A print never stops the parser.
            let _ = apply(Action::Print(&self.print));
            self.print.clear();
        }
    }

    fn code_point(&mut self, c: char, apply: &mut impl FnMut(Action<'_>) -> Flow) -> Flow {
        let code = u32::from(c);
        // xterm's read-ahead: a print run takes everything from a space up but
        // DEL and the C1 controls.
        if !self.print.is_empty() {
            if code >= 0x20 && !(0x7F..0xA0).contains(&code) {
                self.print.push(c);
                return Flow::Continue;
            }
            self.end_runs(apply);
        }

        // CAN and SUB end a string without its handler; anything else ends
        // it with success.
        let success = code != 0x18 && code != 0x1A;
        let transition = table::transition(self.state, code);
        let mut next = transition & 0x0F;
        let mut flow = Flow::Continue;
        match transition >> 4 {
            table::PRINT => self.print.push(c),
            table::EXECUTE => flow = apply(Action::Execute(c)),
            table::CSI_DISPATCH => {
                flow = apply(Action::Csi {
                    ident: self.collect << 8 | code,
                    params: &self.params,
                });
            }
            table::PARAM => match code {
                0x3B => self.params.add_param(0),
                0x3A => self.params.add_sub_param(-1),
                _ => self.params.add_digit(code as i32 - 0x30),
            },
            table::COLLECT => self.collect = self.collect << 8 | code,
            table::ESC_DISPATCH => {
                flow = apply(Action::Esc {
                    ident: self.collect << 8 | code,
                });
            }
            table::CLEAR => self.clear(),
            table::DCS_HOOK => self.dcs.hook(self.collect << 8 | code),
            table::DCS_PUT => self.dcs.put(c),
            table::DCS_UNHOOK => {
                flow = apply(Action::DcsUnhook(self.dcs.end(success)));
                self.dcs.payload.clear();
                if code == 0x1B {
                    next |= table::ESCAPE;
                }
                self.clear();
            }
            table::OSC_START => self.osc.start(),
            table::OSC_PUT => self.osc.put(c),
            table::OSC_END => {
                flow = apply(Action::OscEnd(self.osc.end(success, code == 0x07)));
                self.osc.payload.clear();
                if code == 0x1B {
                    next |= table::ESCAPE;
                }
                self.clear();
            }
            // IGNORE, and ERROR: xterm's error handler changes nothing.
            _ => {}
        }
        self.state = next;
        flow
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
    payload: Payload,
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
        self.payload.clear();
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
            OscPhase::Payload if self.collecting => self.payload.push(c),
            _ => {}
        }
    }

    fn collects(&self) -> bool {
        self.handled().is_some()
    }

    fn handled(&self) -> Option<OscId> {
        self.id.and_then(OscId::from_number)
    }

    /// The OSC, if it is to be applied. One that ends before its `;` is
    /// applied with no data.
    fn end(&mut self, success: bool, bell: bool) -> Option<Osc<'_>> {
        let complete = match std::mem::take(&mut self.phase) {
            OscPhase::Id => self.collects(),
            OscPhase::Payload => self.collecting && !self.payload.over_limit,
            OscPhase::Start | OscPhase::Abort => false,
        };
        let id = self.handled()?;
        (complete && success).then_some(Osc {
            id,
            data: &self.payload.data,
            bell,
        })
    }
}

/// xterm's `DcsParser` with a `DcsHandler` on each collected sequence.
#[derive(Debug, Default)]
struct DcsCollector {
    /// The sequence while it is a collected one.
    id: Option<DcsId>,
    payload: Payload,
}

impl DcsCollector {
    /// The DCS's final byte: the data that follows is collected when the
    /// sequence is a collected one. A hook drops whatever an earlier DCS left
    /// unended (one a C1 control broke off).
    fn hook(&mut self, ident: u32) {
        self.id = DcsId::from_ident(ident);
        self.payload.clear();
    }

    fn put(&mut self, c: char) {
        if self.id.is_some() {
            self.payload.push(c);
        }
    }

    /// The DCS, if it is to be applied.
    fn end(&mut self, success: bool) -> Option<Dcs<'_>> {
        let id = self.id.take()?;
        (success && !self.payload.over_limit).then_some(Dcs {
            id,
            data: &self.payload.data,
        })
    }
}

/// A string sequence's data, collected up to xterm's limit.
#[derive(Debug, Default)]
struct Payload {
    data: String,
    /// `data`'s length in UTF-16 units, as xterm measures its string.
    units: usize,
    over_limit: bool,
}

impl Payload {
    /// Empties the data; a large buffer is freed rather than kept.
    fn clear(&mut self) {
        if self.data.capacity() > KEPT_CAPACITY {
            self.data = String::new();
        } else {
            self.data.clear();
        }
        self.units = 0;
        self.over_limit = false;
    }

    fn push(&mut self, c: char) {
        if self.over_limit {
            return;
        }
        self.data.push(c);
        self.units += c.len_utf16();
        if self.units > PAYLOAD_LIMIT {
            self.data = String::new();
            self.over_limit = true;
        }
    }
}
