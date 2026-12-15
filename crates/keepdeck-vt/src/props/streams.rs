//! The fuzz grammar: what a program may send and what a pane may do, as
//! proptest strategies. A stream is a list of steps; a `Bytes` step is a few
//! pieces of the grammar, written back to back.

use std::fmt;

use proptest::collection::vec;
use proptest::prelude::*;

use crate::{Mods, MouseAction, MouseButton, MouseEvent, Palette, Setup};

const ESC: &[u8] = b"\x1b";
const CSI: &[u8] = b"\x1b[";
const OSC: &[u8] = b"\x1b]";
const ST: &[u8] = b"\x1b\\";
const BEL: &[u8] = b"\x07";

/// The longest OSC payload xterm collects (`PAYLOAD_LIMIT`).
const PAYLOAD_LIMIT: usize = 10_000_000;

/// What the grammar may write besides the sequences themselves.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Grammar {
    /// The largest number a parameter takes: xterm loops once per count, so
    /// a stream for it keeps its counts within the screen.
    pub(crate) max_param: u64,
    /// Whether one OSC in 64 runs past the payload limit.
    pub(crate) over_limit: bool,
}

/// The fuzzing's grammar: any number, payloads past the limit.
pub(crate) const FUZZ: Grammar = Grammar {
    max_param: u64::MAX,
    over_limit: true,
};

/// What a pane does to the emulator, one step at a time.
#[derive(Clone)]
pub(crate) enum Step {
    /// The program's bytes.
    Bytes(Vec<u8>),
    /// A resize to `cols` × `rows`, or to the size it has (`None`).
    Resize(Option<(usize, usize)>),
    Focus(bool),
    /// The caller closes a synchronized update.
    EndSync,
    /// A mouse event; its cell is taken modulo the screen's size.
    Mouse(MouseEvent),
    /// A wheel turn of a number of lines.
    Wheel(MouseEvent, u32),
    /// The caller takes the replies, the facts and the changes.
    Take,
}

impl fmt::Debug for Step {
    /// Bytes as an escaped string, so a failing case reads as what was
    /// sent.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Bytes(bytes) if bytes.len() > 4096 => {
                write!(
                    f,
                    "Bytes({} bytes: {}…)",
                    bytes.len(),
                    bytes[..64].escape_ascii()
                )
            }
            Self::Bytes(bytes) => write!(f, "Bytes(b\"{}\")", bytes.escape_ascii()),
            Self::Resize(size) => write!(f, "Resize({size:?})"),
            Self::Focus(focused) => write!(f, "Focus({focused})"),
            Self::EndSync => write!(f, "EndSync"),
            Self::Mouse(event) => write!(f, "Mouse({event:?})"),
            Self::Wheel(event, lines) => write!(f, "Wheel({event:?}, {lines})"),
            Self::Take => write!(f, "Take"),
        }
    }
}

/// A case's start: any size (clamped by `VtEmulator::new`), a short history
/// so it fills often, both LNM and cursor blink either way, and a palette of
/// computed sentinels.
pub(crate) fn setup() -> impl Strategy<Value = Setup> {
    (
        size(300, 12),
        size(120, 8),
        0..=64usize,
        any::<bool>(),
        any::<bool>(),
        any::<u8>(),
    )
        .prop_map(
            |(cols, rows, scrollback, new_line_mode, cursor_blink, seed)| Setup {
                cols,
                rows,
                scrollback,
                palette: palette(seed),
                new_line_mode,
                cursor_blink,
            },
        )
}

/// A size up to `max`, small ones (up to `small`) three times in four: the
/// edges are reached more often on a small screen.
fn size(max: usize, small: usize) -> impl Strategy<Value = usize> {
    prop_oneof![3 => 0..=small, 1 => 0..=max]
}

/// Each colour its own, computed from `seed`.
pub(crate) fn palette(seed: u8) -> Palette {
    let colour = |i: u8| {
        [
            seed.wrapping_add(i),
            seed.wrapping_add(i).wrapping_mul(3),
            i,
        ]
    };
    let mut ansi = [[0; 3]; 16];
    for (i, slot) in (0u8..).zip(ansi.iter_mut()) {
        *slot = colour(i + 3);
    }
    Palette {
        foreground: colour(0),
        background: colour(1),
        cursor: colour(2),
        ansi,
    }
}

/// The steps of a case.
pub(crate) fn steps(max: usize) -> impl Strategy<Value = Vec<Step>> {
    vec(step(), 1..=max)
}

pub(crate) fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        16 => bytes(FUZZ).prop_map(Step::Bytes),
        3 => resize(),
        1 => any::<bool>().prop_map(Step::Focus),
        1 => Just(Step::EndSync),
        1 => mouse().prop_map(Step::Mouse),
        1 => (mouse(), 0..4u32).prop_map(|(event, lines)| Step::Wheel(event, lines)),
        2 => Just(Step::Take),
    ]
}

pub(crate) fn resize() -> impl Strategy<Value = Step> {
    prop_oneof![
        15 => (size(300, 12), size(120, 8)).prop_map(|size| Step::Resize(Some(size))),
        1 => Just(Step::Resize(None)),
    ]
}

fn mouse() -> impl Strategy<Value = MouseEvent> {
    let button = prop_oneof![
        Just(MouseButton::Left),
        Just(MouseButton::Middle),
        Just(MouseButton::Right),
        Just(MouseButton::None),
        Just(MouseButton::Wheel),
    ];
    let action = prop_oneof![
        Just(MouseAction::Up),
        Just(MouseAction::Down),
        Just(MouseAction::Move),
    ];
    let mods = (any::<bool>(), any::<bool>(), any::<bool>(), any::<bool>()).prop_map(
        |(shift, alt, ctrl, meta)| Mods {
            shift,
            alt,
            ctrl,
            meta,
        },
    );
    (
        0..=300usize,
        0..=120usize,
        any::<u32>(),
        any::<u32>(),
        button,
        action,
        mods,
    )
        .prop_map(|(col, row, x, y, button, action, mods)| MouseEvent {
            col,
            row,
            x: x % 4000,
            y: y % 4000,
            button,
            action,
            mods,
        })
}

/// One `Bytes` step: a few pieces back to back.
pub(crate) fn bytes(g: Grammar) -> impl Strategy<Value = Vec<u8>> {
    vec(piece(g), 1..8).prop_map(|pieces| pieces.concat())
}

/// One piece of the grammar.
pub(crate) fn piece(g: Grammar) -> impl Strategy<Value = Vec<u8>> {
    prop_oneof![
        10 => ascii(),
        8 => text(),
        2 => invalid_utf8(),
        3 => controls(),
        8 => csi(g),
        4 => decset(),
        1 => decstbm(),
        3 => osc(g),
        1 => dcs(g),
        3 => esc(),
        1 => string(),
        1 => Just(b"\x1bc".to_vec()),
        1 => Just(b"\x1b[3J".to_vec()),
    ]
}

/// Printable ASCII, short runs and runs that wrap.
pub(crate) fn ascii() -> impl Strategy<Value = Vec<u8>> {
    prop_oneof![
        4 => vec(0x20u8..0x7F, 1..24),
        1 => vec(0x20u8..0x7F, 24..400),
    ]
}

/// UTF-8 text of clusters.
fn text() -> impl Strategy<Value = Vec<u8>> {
    clusters().prop_map(|chars| chars.into_iter().collect::<String>().into_bytes())
}

/// A sequence of code points that make clusters: single code points of
/// every kind, and whole clusters.
pub(crate) fn clusters() -> impl Strategy<Value = Vec<char>> {
    vec(
        prop_oneof![4 => code_point().prop_map(|c| vec![c]), 1 => cluster()],
        1..12,
    )
    .prop_map(|parts| parts.concat())
}

/// The code points clusters are made of.
pub(crate) fn code_point() -> impl Strategy<Value = char> {
    prop_oneof![
        // Letters, digits and the keycap bases.
        3 => any_of(&[('a', 'z'), ('0', '9'), ('#', '#'), ('*', '*')]),
        // CJK, Hangul syllables, fullwidth forms.
        2 => any_of(&[('\u{4E00}', '\u{9FFF}'), ('\u{AC00}', '\u{D7A3}'), ('\u{FF01}', '\u{FF5E}')]),
        // Emoji and text-default symbols, the modifiers, regional indicators.
        3 => any_of(&[
            ('\u{1F300}', '\u{1FAFF}'),
            ('\u{2600}', '\u{27BF}'),
            ('\u{2300}', '\u{23FF}'),
            ('\u{1F3FB}', '\u{1F3FF}'),
            ('\u{1F1E6}', '\u{1F1FF}'),
        ]),
        // Combining marks, VS15/16, ZWJ, the keycap.
        3 => any_of(&[
            ('\u{300}', '\u{36F}'),
            ('\u{20D0}', '\u{20FF}'),
            ('\u{FE0E}', '\u{FE0F}'),
            ('\u{200D}', '\u{200D}'),
        ]),
        // Hangul jamo: leading, vowel and trailing.
        2 => any_of(&[
            ('\u{1100}', '\u{11FF}'),
            ('\u{A960}', '\u{A97C}'),
            ('\u{D7B0}', '\u{D7FB}'),
        ]),
        // Indic: Devanagari and Myanmar consonants, viramas, spacing and
        // other marks; Tamil and Thai vowels.
        3 => any_of(&[
            ('\u{915}', '\u{939}'),
            ('\u{93C}', '\u{94D}'),
            ('\u{903}', '\u{903}'),
            ('\u{1000}', '\u{1021}'),
            ('\u{1039}', '\u{103A}'),
            ('\u{B95}', '\u{B95}'),
            ('\u{BBE}', '\u{BC2}'),
            ('\u{E01}', '\u{E2E}'),
            ('\u{E31}', '\u{E3A}'),
        ]),
        // Prepended concatenation marks.
        1 => any_of(&[
            ('\u{600}', '\u{605}'),
            ('\u{6DD}', '\u{6DD}'),
            ('\u{70F}', '\u{70F}'),
            ('\u{890}', '\u{891}'),
            ('\u{8E2}', '\u{8E2}'),
            ('\u{110BD}', '\u{110BD}'),
            ('\u{D4E}', '\u{D4E}'),
        ]),
        // Default-ignorables, tags among them.
        2 => any_of(&[
            ('\u{AD}', '\u{AD}'),
            ('\u{34F}', '\u{34F}'),
            ('\u{115F}', '\u{1160}'),
            ('\u{180B}', '\u{180F}'),
            ('\u{200B}', '\u{200F}'),
            ('\u{2060}', '\u{2064}'),
            ('\u{3164}', '\u{3164}'),
            ('\u{FFA0}', '\u{FFA0}'),
            ('\u{E0001}', '\u{E0001}'),
            ('\u{E0020}', '\u{E007F}'),
            ('\u{E0100}', '\u{E01EF}'),
        ]),
        // Katakana and their halfwidth forms with the sound marks.
        1 => any_of(&[('\u{30A1}', '\u{30FA}'), ('\u{FF66}', '\u{FF9F}')]),
        // Punctuation whose UTF-8 starts E2 80.
        1 => any_of(&[('\u{2010}', '\u{2027}')]),
        1 => any::<char>(),
    ]
}

/// A code point from one of the ranges, the ranges taken alike.
fn any_of(ranges: &'static [(char, char)]) -> impl Strategy<Value = char> {
    (0..ranges.len(), any::<u32>()).prop_map(move |(at, n)| {
        let (low, high) = ranges[at];
        let span = u32::from(high) - u32::from(low) + 1;
        char::from_u32(u32::from(low) + n % span).unwrap_or(low)
    })
}

/// Whole clusters: keycaps, flags, ZWJ sequences, tags, modified emoji,
/// Indic clusters wider than two cells, conjuncts, jamo syllables,
/// halfwidth sound marks, and a joiner run past the cap.
fn cluster() -> impl Strategy<Value = Vec<char>> {
    let fixed = |s: &'static str| Just(s.chars().collect::<Vec<char>>());
    prop_oneof![
        fixed("1\u{FE0F}\u{20E3}"),
        fixed("#\u{20E3}"),
        fixed("\u{1F1FA}\u{1F1E6}"),
        fixed("\u{1F1E6}\u{1F1E6}\u{1F1E6}"),
        fixed("\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}"),
        fixed("\u{2764}\u{FE0F}\u{200D}\u{1F525}"),
        fixed("\u{2764}\u{FE0F}\u{200D}"),
        fixed("\u{1F3F4}\u{E0067}\u{E0062}\u{E0065}\u{E006E}\u{E0067}\u{E007F}"),
        fixed("\u{261D}\u{1F3FD}"),
        fixed("\u{261D}\u{FE0F}\u{1F3FD}"),
        fixed("\u{1F44D}\u{1F3FD}"),
        fixed("\u{915}\u{94B}\u{903}"),
        fixed("\u{915}\u{94D}\u{937}"),
        fixed("\u{915}\u{93F}"),
        fixed("\u{1000}\u{1039}\u{1000}"),
        fixed("\u{1100}\u{1161}\u{11A8}"),
        fixed("\u{1100}\u{1100}\u{1161}"),
        fixed("\u{30AB}\u{FF9E}"),
        fixed("\u{FF76}\u{FF9E}"),
        fixed("\u{B95}\u{BBE}"),
        fixed("\u{E01}\u{E33}"),
        fixed("\u{600}1"),
        fixed("e\u{301}\u{302}"),
        fixed("a\u{200B}\u{301}"),
        Just(
            std::iter::once('e')
                .chain(std::iter::repeat_n('\u{301}', 40))
                .collect()
        ),
    ]
}

/// Invalid bytes and cut sequences.
fn invalid_utf8() -> impl Strategy<Value = Vec<u8>> {
    prop_oneof![
        vec(0x80u8..=0xFF, 1..4),
        Just(vec![0xE2, 0x80]),
        Just(vec![0xE2]),
        Just(vec![0xF0, 0x9F, 0x98]),
        Just(vec![0xC0, 0xAF]),
        Just(vec![0xED, 0xA0, 0x80]),
        Just(vec![0xF4, 0x90, 0x80, 0x80]),
        Just(vec![0xEF, 0xBB, 0xBF]),
    ]
}

/// C0 controls and UTF-8 C1 controls.
fn controls() -> impl Strategy<Value = Vec<u8>> {
    prop_oneof![
        3 => vec(prop_oneof![0u8..0x20, Just(0x7F)], 1..4),
        1 => (0x80u8..0xA0).prop_map(|c| vec![0xC2, c]),
    ]
}

/// The finals xterm registers, and the start-up probes' finals.
const CSI_FINALS: &[u8] = b"@ABCDEFGHIJKLMPSTXZ`abcdefghlmnpqrstu}~qyx|{";

/// A CSI sequence: any prefix, 0–40 parameters (huge ones and sub-parameters
/// included), any registered intermediate and final; sometimes a control
/// inside.
fn csi(g: Grammar) -> impl Strategy<Value = Vec<u8>> {
    let prefix = prop_oneof![4 => Just(None), 1 => prop_oneof![Just(b'?'), Just(b'>'), Just(b'<'), Just(b'=')].prop_map(Some)];
    let intermediate = prop_oneof![
        6 => Just(None),
        1 => prop_oneof![Just(b' '), Just(b'!'), Just(b'"'), Just(b'$'), Just(b'\''), Just(b'#')].prop_map(Some),
    ];
    let control = prop_oneof![6 => Just(None), 1 => (0u8..0x20).prop_map(Some)];
    let introducer = prop_oneof![4 => Just(CSI.to_vec()), 1 => Just(vec![0xC2, 0x9B])];
    (
        introducer,
        prefix,
        vec(param(g), 0..=40),
        intermediate,
        control,
        0..CSI_FINALS.len(),
    )
        .prop_map(
            |(introducer, prefix, params, intermediate, control, last)| {
                let mut out = introducer;
                out.extend(prefix);
                for (i, param) in params.iter().enumerate() {
                    if i > 0 {
                        out.push(b';');
                    }
                    out.extend_from_slice(param);
                }
                out.extend(control);
                out.extend(intermediate);
                out.push(CSI_FINALS[last]);
                out
            },
        )
}

/// A parameter: empty, small, huge, or with sub-parameters.
fn param(g: Grammar) -> impl Strategy<Value = Vec<u8>> {
    let number = move |n: u64| n.min(g.max_param).to_string();
    prop_oneof![
        1 => Just(Vec::new()),
        8 => (0u64..12).prop_map(move |n| number(n).into_bytes()),
        2 => (0u64..300).prop_map(move |n| number(n).into_bytes()),
        1 => prop_oneof![Just(65_535u64), Just(2_147_483_647), Just(4_294_967_296), Just(99_999_999_999)]
            .prop_map(move |n| number(n).into_bytes()),
        1 => vec(0u64..300, 1..4).prop_map(move |subs| {
            subs.into_iter().map(number).collect::<Vec<_>>().join(":").into_bytes()
        }),
    ]
}

/// The DEC private modes of the screen and the input, the alternate screen
/// and 2026 weighted up.
const MODES: &[u32] = &[
    1, 2, 3, 5, 6, 7, 8, 9, 12, 25, 45, 47, 66, 67, 1000, 1002, 1003, 1004, 1005, 1006, 1015, 1016,
    1047, 1048, 2004,
];

fn decset() -> impl Strategy<Value = Vec<u8>> {
    let mode = prop_oneof![
        3 => Just(1049u32),
        3 => Just(2026),
        4 => (0..MODES.len()).prop_map(|at| MODES[at]),
    ];
    (vec(mode, 1..3), any::<bool>()).prop_map(|(modes, on)| {
        let modes: Vec<String> = modes.iter().map(u32::to_string).collect();
        let last = if on { 'h' } else { 'l' };
        format!("\x1b[?{}{last}", modes.join(";")).into_bytes()
    })
}

fn decstbm() -> impl Strategy<Value = Vec<u8>> {
    (0u32..130, 0u32..130).prop_map(|(top, bottom)| format!("\x1b[{top};{bottom}r").into_bytes())
}

/// The OSC ids keepdeck-vt handles, and one it does not.
const OSC_IDS: &[u32] = &[
    0, 1, 2, 4, 7, 8, 10, 11, 12, 52, 104, 110, 111, 112, 133, 7501, 777,
];

/// An OSC with a random payload, ended by BEL, ST or nothing; one in 64 is
/// long, past the payload limit when the grammar allows.
fn osc(g: Grammar) -> impl Strategy<Value = Vec<u8>> {
    let end = one_of(&[BEL, ST, b"\xc2\x9c", b""]);
    let payload = prop_oneof![
        3 => vec(0x20u8..0x7F, 0..24),
        2 => osc_payload(),
        1 => text(),
        1 => vec(any::<u8>(), 0..16),
    ];
    prop_oneof![
        63 => (0..OSC_IDS.len(), payload, end).prop_map(|(at, payload, end)| {
            let mut out = OSC.to_vec();
            out.extend_from_slice(OSC_IDS[at].to_string().as_bytes());
            out.push(b';');
            out.extend(payload);
            out.extend_from_slice(end);
            out
        }),
        1 => (0..OSC_IDS.len()).prop_map(move |at| {
            let mut out = OSC.to_vec();
            out.extend_from_slice(OSC_IDS[at].to_string().as_bytes());
            out.push(b';');
            let length = if g.over_limit { PAYLOAD_LIMIT + 1 } else { 64 };
            out.resize(out.len() + length, b'a');
            out.extend_from_slice(BEL);
            out
        }),
    ]
}

/// Payloads shaped like the ones the handled OSCs read.
fn osc_payload() -> impl Strategy<Value = Vec<u8>> {
    let fixed = |s: &'static str| Just(s.as_bytes().to_vec());
    prop_oneof![
        fixed("?"),
        fixed("1;?"),
        fixed("1;#123456;2;?"),
        fixed("rgb:1/22/333"),
        fixed("c;aGVsbG8="),
        fixed("c;?"),
        fixed(";;"),
        fixed("id=1;https://example.com/a"),
        fixed(";"),
        fixed("file://host/tmp/dir"),
        fixed("A"),
        fixed("B"),
        fixed("D;0"),
        fixed("1;2;3"),
    ]
}

/// DECRQSS, and DCS of any shape, ended or not.
fn dcs(g: Grammar) -> impl Strategy<Value = Vec<u8>> {
    let setting = prop_oneof![
        Just("\"q"),
        Just("\"p"),
        Just("r"),
        Just("m"),
        Just(" q"),
        Just("x"),
    ];
    prop_oneof![
        setting.prop_map(|setting| format!("\x1bP$q{setting}\x1b\\").into_bytes()),
        (
            vec(param(g), 0..4),
            0x40u8..0x7F,
            vec(any::<u8>(), 0..24),
            any::<bool>()
        )
            .prop_map(|(params, last, data, ended)| {
                let mut out = b"\x1bP".to_vec();
                out.extend(params.join(&b';'));
                out.push(last);
                out.extend(data);
                if ended {
                    out.extend_from_slice(ST);
                }
                out
            }),
    ]
}

/// ESC sequences: the registered ones, the charset designations and some
/// unknown.
fn esc() -> impl Strategy<Value = Vec<u8>> {
    let registered = one_of(&[
        b"7", b"8", b"D", b"E", b"H", b"M", b"=", b">", b"n", b"o", b"|", b"}", b"~", b"%@", b"%G",
        b"#8", b"N", b"O",
    ]);
    let designation = (
        prop_oneof![
            Just(b'('),
            Just(b')'),
            Just(b'*'),
            Just(b'+'),
            Just(b'-'),
            Just(b'.'),
            Just(b'/')
        ],
        prop_oneof![
            Just(b'0'),
            Just(b'A'),
            Just(b'B'),
            Just(b'4'),
            Just(b'C'),
            Just(b'5'),
            Just(b'R'),
            Just(b'Q'),
            Just(b'K'),
            Just(b'Y'),
            Just(b'E'),
            Just(b'6'),
            Just(b'Z'),
            Just(b'H'),
            Just(b'7'),
            Just(b'='),
            Just(b'%'),
            Just(b'`'),
            Just(b'X')
        ],
    )
        .prop_map(|(intermediate, last)| vec![intermediate, last]);
    let unknown =
        (0x20u8..0x30, 0x30u8..0x7F).prop_map(|(intermediate, last)| vec![intermediate, last]);
    prop_oneof![
        3 => registered.prop_map(<[u8]>::to_vec),
        3 => designation,
        1 => unknown,
        1 => (0x30u8..0x7F).prop_map(|last| vec![last]),
    ]
    .prop_map(|rest| [ESC, &rest].concat())
}

/// SOS, PM and APC strings, non-ASCII inside, ended by ST or not.
fn string() -> impl Strategy<Value = Vec<u8>> {
    let start = one_of(&[
        b"\x1bX",
        b"\x1b^",
        b"\x1b_",
        b"\xc2\x98",
        b"\xc2\x9e",
        b"\xc2\x9f",
    ]);
    let end = one_of(&[ST, b"\xc2\x9c", b""]);
    (start, vec(0x20u8..0x7F, 0..12), text(), end)
        .prop_map(|(start, ascii, text, end)| [start, &ascii, &text, end].concat())
}

/// One of `choices`, taken alike.
fn one_of(choices: &'static [&'static [u8]]) -> impl Strategy<Value = &'static [u8]> {
    (0..choices.len()).prop_map(move |at| choices[at])
}
