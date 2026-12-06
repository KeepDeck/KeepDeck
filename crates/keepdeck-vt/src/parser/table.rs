//! xterm's VT500 transition table (`VT500_TRANSITION_TABLE`,
//! `common/parser/EscapeSequenceParser.ts`), built by the same calls in the same
//! order, its default ERROR transition included. An entry is
//! `action << 4 | next state`; a code point from U+00A0 up reads the entry of
//! 0xA0.

pub(crate) const GROUND: u8 = 0;
pub(crate) const ESCAPE: u8 = 1;
pub(crate) const ESCAPE_INTERMEDIATE: u8 = 2;
pub(crate) const CSI_ENTRY: u8 = 3;
pub(crate) const CSI_PARAM: u8 = 4;
pub(crate) const CSI_INTERMEDIATE: u8 = 5;
pub(crate) const CSI_IGNORE: u8 = 6;
pub(crate) const SOS_PM_APC_STRING: u8 = 7;
pub(crate) const OSC_STRING: u8 = 8;
pub(crate) const DCS_ENTRY: u8 = 9;
pub(crate) const DCS_PARAM: u8 = 10;
pub(crate) const DCS_IGNORE: u8 = 11;
pub(crate) const DCS_INTERMEDIATE: u8 = 12;
pub(crate) const DCS_PASSTHROUGH: u8 = 13;

pub(crate) const IGNORE: u8 = 0;
pub(crate) const ERROR: u8 = 1;
pub(crate) const PRINT: u8 = 2;
pub(crate) const EXECUTE: u8 = 3;
pub(crate) const OSC_START: u8 = 4;
pub(crate) const OSC_PUT: u8 = 5;
pub(crate) const OSC_END: u8 = 6;
pub(crate) const CSI_DISPATCH: u8 = 7;
pub(crate) const PARAM: u8 = 8;
pub(crate) const COLLECT: u8 = 9;
pub(crate) const ESC_DISPATCH: u8 = 10;
pub(crate) const CLEAR: u8 = 11;
pub(crate) const DCS_HOOK: u8 = 12;
pub(crate) const DCS_PUT: u8 = 13;
pub(crate) const DCS_UNHOOK: u8 = 14;

const STATES: usize = 14;
/// The pseudo-code every code point from U+00A0 up is looked up as.
const NON_ASCII_PRINTABLE: u32 = 0xA0;

/// The transition for code point `code` in `state`.
pub(crate) fn transition(state: u8, code: u32) -> u8 {
    let code = code.min(NON_ASCII_PRINTABLE) as usize;
    TABLE[usize::from(state) << 8 | code]
}

static TABLE: [u8; STATES << 8] = build();

/// A code list: either a range `start..end` or the listed codes.
enum Codes<'a> {
    Range(u8, u16),
    List(&'a [u8]),
}

const fn add(table: &mut [u8; STATES << 8], codes: Codes, state: u8, action: u8, next: u8) {
    let entry = action << 4 | next;
    let base = (state as usize) << 8;
    match codes {
        Codes::Range(start, end) => {
            let mut code = start as usize;
            while code < end as usize {
                table[base | code] = entry;
                code += 1;
            }
        }
        Codes::List(list) => {
            let mut i = 0;
            while i < list.len() {
                table[base | list[i] as usize] = entry;
                i += 1;
            }
        }
    }
}

/// `r(start, end)`: the codes `start..end`.
const fn r(start: u8, end: u16) -> Codes<'static> {
    Codes::Range(start, end)
}

const PRINTABLES: Codes<'static> = Codes::Range(0x20, 0x7F);
/// 0x00–0x17, 0x19, 0x1C–0x1F.
const EXECUTABLES: &[u8] = &[
    0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0A, 0x0B, 0x0C, 0x0D, 0x0E, 0x0F,
    0x10, 0x11, 0x12, 0x13, 0x14, 0x15, 0x16, 0x17, 0x19, 0x1C, 0x1D, 0x1E, 0x1F,
];

const fn build() -> [u8; STATES << 8] {
    let mut t = [ERROR << 4 | GROUND; STATES << 8];
    let exec = Codes::List(EXECUTABLES);

    add(&mut t, PRINTABLES, GROUND, PRINT, GROUND);
    // The "anywhere" rules.
    let mut state = 0;
    while state < STATES as u8 {
        add(
            &mut t,
            Codes::List(&[0x18, 0x1A, 0x99, 0x9A]),
            state,
            EXECUTE,
            GROUND,
        );
        add(&mut t, r(0x80, 0x90), state, EXECUTE, GROUND);
        add(&mut t, r(0x90, 0x98), state, EXECUTE, GROUND);
        add(&mut t, Codes::List(&[0x9C]), state, IGNORE, GROUND);
        add(&mut t, Codes::List(&[0x1B]), state, CLEAR, ESCAPE);
        add(&mut t, Codes::List(&[0x9D]), state, OSC_START, OSC_STRING);
        add(
            &mut t,
            Codes::List(&[0x98, 0x9E, 0x9F]),
            state,
            IGNORE,
            SOS_PM_APC_STRING,
        );
        add(&mut t, Codes::List(&[0x9B]), state, CLEAR, CSI_ENTRY);
        add(&mut t, Codes::List(&[0x90]), state, CLEAR, DCS_ENTRY);
        state += 1;
    }
    // Executables and 0x7F.
    add(&mut t, Codes::List(EXECUTABLES), GROUND, EXECUTE, GROUND);
    add(&mut t, Codes::List(EXECUTABLES), ESCAPE, EXECUTE, ESCAPE);
    add(&mut t, Codes::List(&[0x7F]), ESCAPE, IGNORE, ESCAPE);
    add(
        &mut t,
        Codes::List(EXECUTABLES),
        OSC_STRING,
        IGNORE,
        OSC_STRING,
    );
    add(
        &mut t,
        Codes::List(EXECUTABLES),
        CSI_ENTRY,
        EXECUTE,
        CSI_ENTRY,
    );
    add(&mut t, Codes::List(&[0x7F]), CSI_ENTRY, IGNORE, CSI_ENTRY);
    add(
        &mut t,
        Codes::List(EXECUTABLES),
        CSI_PARAM,
        EXECUTE,
        CSI_PARAM,
    );
    add(&mut t, Codes::List(&[0x7F]), CSI_PARAM, IGNORE, CSI_PARAM);
    add(
        &mut t,
        Codes::List(EXECUTABLES),
        CSI_IGNORE,
        EXECUTE,
        CSI_IGNORE,
    );
    add(
        &mut t,
        Codes::List(EXECUTABLES),
        CSI_INTERMEDIATE,
        EXECUTE,
        CSI_INTERMEDIATE,
    );
    add(
        &mut t,
        Codes::List(&[0x7F]),
        CSI_INTERMEDIATE,
        IGNORE,
        CSI_INTERMEDIATE,
    );
    add(
        &mut t,
        Codes::List(EXECUTABLES),
        ESCAPE_INTERMEDIATE,
        EXECUTE,
        ESCAPE_INTERMEDIATE,
    );
    add(
        &mut t,
        Codes::List(&[0x7F]),
        ESCAPE_INTERMEDIATE,
        IGNORE,
        ESCAPE_INTERMEDIATE,
    );
    // OSC.
    add(&mut t, Codes::List(&[0x5D]), ESCAPE, OSC_START, OSC_STRING);
    add(&mut t, PRINTABLES, OSC_STRING, OSC_PUT, OSC_STRING);
    add(
        &mut t,
        Codes::List(&[0x7F]),
        OSC_STRING,
        OSC_PUT,
        OSC_STRING,
    );
    add(
        &mut t,
        Codes::List(&[0x9C, 0x1B, 0x18, 0x1A, 0x07]),
        OSC_STRING,
        OSC_END,
        GROUND,
    );
    add(&mut t, r(0x1C, 0x20), OSC_STRING, IGNORE, OSC_STRING);
    // SOS, PM and APC do nothing.
    add(
        &mut t,
        Codes::List(&[0x58, 0x5E, 0x5F]),
        ESCAPE,
        IGNORE,
        SOS_PM_APC_STRING,
    );
    add(
        &mut t,
        PRINTABLES,
        SOS_PM_APC_STRING,
        IGNORE,
        SOS_PM_APC_STRING,
    );
    add(
        &mut t,
        Codes::List(EXECUTABLES),
        SOS_PM_APC_STRING,
        IGNORE,
        SOS_PM_APC_STRING,
    );
    add(
        &mut t,
        Codes::List(&[0x9C]),
        SOS_PM_APC_STRING,
        IGNORE,
        GROUND,
    );
    add(
        &mut t,
        Codes::List(&[0x7F]),
        SOS_PM_APC_STRING,
        IGNORE,
        SOS_PM_APC_STRING,
    );
    // CSI.
    add(&mut t, Codes::List(&[0x5B]), ESCAPE, CLEAR, CSI_ENTRY);
    add(&mut t, r(0x40, 0x7F), CSI_ENTRY, CSI_DISPATCH, GROUND);
    add(&mut t, r(0x30, 0x3C), CSI_ENTRY, PARAM, CSI_PARAM);
    add(
        &mut t,
        Codes::List(&[0x3C, 0x3D, 0x3E, 0x3F]),
        CSI_ENTRY,
        COLLECT,
        CSI_PARAM,
    );
    add(&mut t, r(0x30, 0x3C), CSI_PARAM, PARAM, CSI_PARAM);
    add(&mut t, r(0x40, 0x7F), CSI_PARAM, CSI_DISPATCH, GROUND);
    add(
        &mut t,
        Codes::List(&[0x3C, 0x3D, 0x3E, 0x3F]),
        CSI_PARAM,
        IGNORE,
        CSI_IGNORE,
    );
    add(&mut t, r(0x20, 0x40), CSI_IGNORE, IGNORE, CSI_IGNORE);
    add(&mut t, Codes::List(&[0x7F]), CSI_IGNORE, IGNORE, CSI_IGNORE);
    add(&mut t, r(0x40, 0x7F), CSI_IGNORE, IGNORE, GROUND);
    add(&mut t, r(0x20, 0x30), CSI_ENTRY, COLLECT, CSI_INTERMEDIATE);
    add(
        &mut t,
        r(0x20, 0x30),
        CSI_INTERMEDIATE,
        COLLECT,
        CSI_INTERMEDIATE,
    );
    add(&mut t, r(0x30, 0x40), CSI_INTERMEDIATE, IGNORE, CSI_IGNORE);
    add(
        &mut t,
        r(0x40, 0x7F),
        CSI_INTERMEDIATE,
        CSI_DISPATCH,
        GROUND,
    );
    add(&mut t, r(0x20, 0x30), CSI_PARAM, COLLECT, CSI_INTERMEDIATE);
    // ESC intermediates.
    add(&mut t, r(0x20, 0x30), ESCAPE, COLLECT, ESCAPE_INTERMEDIATE);
    add(
        &mut t,
        r(0x20, 0x30),
        ESCAPE_INTERMEDIATE,
        COLLECT,
        ESCAPE_INTERMEDIATE,
    );
    add(
        &mut t,
        r(0x30, 0x7F),
        ESCAPE_INTERMEDIATE,
        ESC_DISPATCH,
        GROUND,
    );
    add(&mut t, r(0x30, 0x50), ESCAPE, ESC_DISPATCH, GROUND);
    add(&mut t, r(0x51, 0x58), ESCAPE, ESC_DISPATCH, GROUND);
    add(
        &mut t,
        Codes::List(&[0x59, 0x5A, 0x5C]),
        ESCAPE,
        ESC_DISPATCH,
        GROUND,
    );
    add(&mut t, r(0x60, 0x7F), ESCAPE, ESC_DISPATCH, GROUND);
    // DCS.
    add(&mut t, Codes::List(&[0x50]), ESCAPE, CLEAR, DCS_ENTRY);
    add(
        &mut t,
        Codes::List(EXECUTABLES),
        DCS_ENTRY,
        IGNORE,
        DCS_ENTRY,
    );
    add(&mut t, Codes::List(&[0x7F]), DCS_ENTRY, IGNORE, DCS_ENTRY);
    add(&mut t, r(0x1C, 0x20), DCS_ENTRY, IGNORE, DCS_ENTRY);
    add(&mut t, r(0x20, 0x30), DCS_ENTRY, COLLECT, DCS_INTERMEDIATE);
    add(&mut t, r(0x30, 0x3C), DCS_ENTRY, PARAM, DCS_PARAM);
    add(
        &mut t,
        Codes::List(&[0x3C, 0x3D, 0x3E, 0x3F]),
        DCS_ENTRY,
        COLLECT,
        DCS_PARAM,
    );
    add(
        &mut t,
        Codes::List(EXECUTABLES),
        DCS_IGNORE,
        IGNORE,
        DCS_IGNORE,
    );
    add(&mut t, r(0x20, 0x80), DCS_IGNORE, IGNORE, DCS_IGNORE);
    add(&mut t, r(0x1C, 0x20), DCS_IGNORE, IGNORE, DCS_IGNORE);
    add(
        &mut t,
        Codes::List(EXECUTABLES),
        DCS_PARAM,
        IGNORE,
        DCS_PARAM,
    );
    add(&mut t, Codes::List(&[0x7F]), DCS_PARAM, IGNORE, DCS_PARAM);
    add(&mut t, r(0x1C, 0x20), DCS_PARAM, IGNORE, DCS_PARAM);
    add(&mut t, r(0x30, 0x3C), DCS_PARAM, PARAM, DCS_PARAM);
    add(
        &mut t,
        Codes::List(&[0x3C, 0x3D, 0x3E, 0x3F]),
        DCS_PARAM,
        IGNORE,
        DCS_IGNORE,
    );
    add(&mut t, r(0x20, 0x30), DCS_PARAM, COLLECT, DCS_INTERMEDIATE);
    add(
        &mut t,
        Codes::List(EXECUTABLES),
        DCS_INTERMEDIATE,
        IGNORE,
        DCS_INTERMEDIATE,
    );
    add(
        &mut t,
        Codes::List(&[0x7F]),
        DCS_INTERMEDIATE,
        IGNORE,
        DCS_INTERMEDIATE,
    );
    add(
        &mut t,
        r(0x1C, 0x20),
        DCS_INTERMEDIATE,
        IGNORE,
        DCS_INTERMEDIATE,
    );
    add(
        &mut t,
        r(0x20, 0x30),
        DCS_INTERMEDIATE,
        COLLECT,
        DCS_INTERMEDIATE,
    );
    add(&mut t, r(0x30, 0x40), DCS_INTERMEDIATE, IGNORE, DCS_IGNORE);
    add(
        &mut t,
        r(0x40, 0x7F),
        DCS_INTERMEDIATE,
        DCS_HOOK,
        DCS_PASSTHROUGH,
    );
    add(&mut t, r(0x40, 0x7F), DCS_PARAM, DCS_HOOK, DCS_PASSTHROUGH);
    add(&mut t, r(0x40, 0x7F), DCS_ENTRY, DCS_HOOK, DCS_PASSTHROUGH);
    add(&mut t, exec, DCS_PASSTHROUGH, DCS_PUT, DCS_PASSTHROUGH);
    add(
        &mut t,
        PRINTABLES,
        DCS_PASSTHROUGH,
        DCS_PUT,
        DCS_PASSTHROUGH,
    );
    add(
        &mut t,
        Codes::List(&[0x7F]),
        DCS_PASSTHROUGH,
        IGNORE,
        DCS_PASSTHROUGH,
    );
    add(
        &mut t,
        Codes::List(&[0x1B, 0x9C, 0x18, 0x1A]),
        DCS_PASSTHROUGH,
        DCS_UNHOOK,
        GROUND,
    );
    // Code points from U+00A0 up.
    let a0 = Codes::List(&[0xA0]);
    add(&mut t, a0, GROUND, PRINT, GROUND);
    add(
        &mut t,
        Codes::List(&[0xA0]),
        OSC_STRING,
        OSC_PUT,
        OSC_STRING,
    );
    add(&mut t, Codes::List(&[0xA0]), CSI_IGNORE, IGNORE, CSI_IGNORE);
    add(&mut t, Codes::List(&[0xA0]), DCS_IGNORE, IGNORE, DCS_IGNORE);
    add(
        &mut t,
        Codes::List(&[0xA0]),
        DCS_PASSTHROUGH,
        DCS_PUT,
        DCS_PASSTHROUGH,
    );
    t
}
