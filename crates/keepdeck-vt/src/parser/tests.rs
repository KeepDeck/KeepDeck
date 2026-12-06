use super::{ident, Action, DcsId, Flow, Parser, KEPT_CAPACITY, PAYLOAD_LIMIT};

/// An action, owned, for comparing.
#[derive(Debug, PartialEq)]
enum Seen {
    Print(String),
    Ascii(String),
    Execute(char),
    Csi(u32, Vec<i32>, Vec<Vec<i32>>),
    Esc(u32),
    DcsEnd(Option<(DcsId, String)>),
    Osc(Option<(u32, String)>),
}

fn parse_chunks(chunks: &[&[u8]]) -> Vec<Seen> {
    let mut parser = Parser::new();
    let mut seen = Vec::new();
    for chunk in chunks {
        let _ = parser.advance(chunk, |action| {
            seen.push(match action {
                Action::Print(chars) => Seen::Print(chars.iter().collect()),
                Action::PrintAscii(run) => Seen::Ascii(String::from_utf8(run.to_vec()).unwrap()),
                Action::Execute(c) => Seen::Execute(c),
                Action::Csi { ident, params } => Seen::Csi(
                    ident,
                    params.iter().collect(),
                    (0..params.len()).map(|i| params.sub(i).to_vec()).collect(),
                ),
                Action::Esc { ident } => Seen::Esc(ident),
                Action::DcsUnhook(dcs) => {
                    Seen::DcsEnd(dcs.map(|dcs| (dcs.id, dcs.data.to_string())))
                }
                Action::OscEnd(osc) => {
                    Seen::Osc(osc.map(|osc| (osc.id as u32, osc.data.to_string())))
                }
            });
            Flow::Continue
        });
    }
    seen
}

fn parse(bytes: &[u8]) -> Vec<Seen> {
    parse_chunks(&[bytes])
}

fn print(text: &str) -> Seen {
    Seen::Print(text.to_string())
}

fn ascii(text: &str) -> Seen {
    Seen::Ascii(text.to_string())
}

fn csi(ident: u32, params: &[i32]) -> Seen {
    Seen::Csi(ident, params.to_vec(), vec![Vec::new(); params.len()])
}

const ST: u32 = ident(b"", b'\\');

#[test]
fn prints_ascii_as_a_byte_run_and_the_rest_as_code_points() {
    assert_eq!(parse("ab€😀".as_bytes()), [ascii("ab"), print("€😀")]);
    assert_eq!(parse("€ab".as_bytes()), [print("€"), ascii("ab")]);
}

#[test]
fn a_control_ends_an_ascii_run() {
    // The run takes 0x20–0x7E only: a C0 control below it executes.
    assert_eq!(
        parse(b"a\x1fb\x20"),
        [ascii("a"), Seen::Execute('\x1f'), ascii("b ")]
    );
}

#[test]
fn ascii_after_partial_utf8_drops_the_partial() {
    // The first ASCII byte after a cut sequence goes through the decoder,
    // which drops the sequence; the run goes on from the next byte.
    assert_eq!(parse(b"\xe2\x82abc"), [print("a"), ascii("bc")]);
    assert_eq!(
        parse_chunks(&[b"\xe2\x82", b"abc"]),
        [print("a"), ascii("bc")]
    );
}

#[test]
fn print_run_ends_at_a_control_and_at_chunk_end() {
    assert_eq!(
        parse_chunks(&[b"a\r\nb", b"c"]),
        [
            ascii("a"),
            Seen::Execute('\r'),
            Seen::Execute('\n'),
            ascii("b"),
            ascii("c")
        ]
    );
}

#[test]
fn del_is_ignored_in_ground() {
    assert_eq!(parse(b"a\x7fb"), [ascii("a"), ascii("b")]);
}

#[test]
fn csi_params_and_sub_params() {
    assert_eq!(
        parse(b"\x1b[1;2:3:4;5m"),
        [Seen::Csi(
            ident(b"", b'm'),
            vec![1, 2, 5],
            vec![vec![], vec![3, 4], vec![]]
        )]
    );
    assert_eq!(
        parse(b"\x1b[38:2::1:2:3m"),
        [Seen::Csi(
            ident(b"", b'm'),
            vec![38],
            vec![vec![2, -1, 1, 2, 3]]
        )]
    );
}

#[test]
fn empty_sequence_has_one_zero_param() {
    assert_eq!(parse(b"\x1b[m"), [csi(ident(b"", b'm'), &[0])]);
    assert_eq!(parse(b"\x1b[;5H"), [csi(ident(b"", b'H'), &[0, 5])]);
}

#[test]
fn prefix_and_intermediates_make_the_ident() {
    assert_eq!(parse(b"\x1b[?25h"), [csi(ident(b"?", b'h'), &[25])]);
    assert_eq!(parse(b"\x1b[>4;2m"), [csi(ident(b">", b'm'), &[4, 2])]);
    assert_eq!(parse(b"\x1b[2 q"), [csi(ident(b" ", b'q'), &[2])]);
    assert_eq!(parse(b"\x1b[?2$p"), [csi(ident(b"?$", b'p'), &[2])]);
}

#[test]
fn params_are_capped_and_clamped() {
    let many = format!("\x1b[{}m", vec!["1"; 40].join(";"));
    let Seen::Csi(_, params, _) = &parse(many.as_bytes())[0] else {
        panic!("a CSI");
    };
    assert_eq!(params.len(), 32);
    assert_eq!(
        parse(b"\x1b[99999999999A"),
        [csi(ident(b"", b'A'), &[0x7FFF_FFFF])]
    );
}

#[test]
fn c0_inside_csi_executes() {
    assert_eq!(
        parse(b"\x1b[1\n2H"),
        [Seen::Execute('\n'), csi(ident(b"", b'H'), &[12])]
    );
}

#[test]
fn non_ascii_in_a_sequence_errors_to_ground() {
    assert_eq!(parse("\x1b[1é2m".as_bytes()), [ascii("2m")]);
    assert_eq!(parse("\x1bé1".as_bytes()), [ascii("1")]);
}

#[test]
fn esc_sequences() {
    assert_eq!(
        parse(b"\x1b7\x1b(0\x1b#8\x1bc"),
        [
            Seen::Esc(ident(b"", b'7')),
            Seen::Esc(ident(b"(", b'0')),
            Seen::Esc(ident(b"#", b'8')),
            Seen::Esc(ident(b"", b'c')),
        ]
    );
}

#[test]
fn c1_controls_execute() {
    assert_eq!(
        parse("\u{84}\u{85}".as_bytes()),
        [Seen::Execute('\u{84}'), Seen::Execute('\u{85}')]
    );
}

#[test]
fn osc_ends_at_bel_st_and_8bit_st() {
    let osc = |id: u32, data: &str| Seen::Osc(Some((id, data.to_string())));
    assert_eq!(parse(b"\x1b]8;;u\x07"), [osc(8, ";u")]);
    assert_eq!(parse(b"\x1b]0;t\x1b\\"), [osc(0, "t"), Seen::Esc(ST)]);
    assert_eq!(
        parse("\x1b]2;t\u{9c}x".as_bytes()),
        [osc(2, "t"), ascii("x")]
    );
}

#[test]
fn osc_split_across_chunks_collects_once() {
    assert_eq!(
        parse_chunks(&[b"\x1b]8;;ht", b"tp\x07"]),
        [Seen::Osc(Some((8, ";http".to_string())))]
    );
}

#[test]
fn uncollected_osc_is_read_and_dropped() {
    assert_eq!(parse(b"\x1b]999;x\x07a"), [Seen::Osc(None), ascii("a")]);
}

#[test]
fn osc_without_payload_applies_with_no_data() {
    assert_eq!(parse(b"\x1b]8\x07"), [Seen::Osc(Some((8, String::new())))]);
}

#[test]
fn osc_cancelled_is_not_applied() {
    assert_eq!(parse(b"\x1b]0;t\x18a"), [Seen::Osc(None), ascii("a")]);
}

#[test]
fn osc_over_the_limit_is_dropped_whole() {
    let mut bytes = b"\x1b]0;".to_vec();
    bytes.extend(std::iter::repeat_n(b'x', PAYLOAD_LIMIT));
    bytes.push(0x07);
    assert_eq!(
        parse(&bytes),
        [Seen::Osc(Some((0, "x".repeat(PAYLOAD_LIMIT))))]
    );
    bytes.insert(4, b'x');
    assert_eq!(parse(&bytes), [Seen::Osc(None)]);
}

#[test]
fn osc_limit_counts_utf16_units() {
    // U+1F600 is two UTF-16 units (and four bytes): 4 999 999 of them and two
    // ASCII bytes are exactly the limit.
    let mut bytes = b"\x1b]0;ab".to_vec();
    bytes.extend("\u{1f600}".repeat(PAYLOAD_LIMIT / 2 - 1).bytes());
    bytes.push(0x07);
    assert!(matches!(&parse(&bytes)[..], [Seen::Osc(Some((0, _)))]));
    bytes.insert(4, b'x');
    assert_eq!(parse(&bytes), [Seen::Osc(None)]);
}

#[test]
fn a_large_payload_is_freed_when_its_sequence_ends() {
    // xterm drops its string at every end; a large one is not kept for the
    // parser's life.
    for (start, end) in [(&b"\x1b]52;c;"[..], 0x07), (b"\x1bP$q", 0x9c)] {
        let mut parser = Parser::new();
        let mut bytes = start.to_vec();
        bytes.extend(std::iter::repeat_n(b'A', 4 * KEPT_CAPACITY));
        bytes.extend(char::from_u32(end).unwrap().to_string().bytes());
        let _ = parser.advance(&bytes, |_| Flow::Continue);
        let kept = parser.osc.payload.data.capacity() + parser.dcs.payload.data.capacity();
        assert!(kept <= KEPT_CAPACITY, "{kept}");
    }
}

#[test]
fn dcs_body_is_eaten_and_st_returns_to_ground() {
    assert_eq!(
        parse(b"\x1bP1+qm\x1b\\x"),
        [Seen::DcsEnd(None), Seen::Esc(ST), ascii("x")]
    );
}

#[test]
fn sos_pm_apc_bodies_are_eaten_and_st_returns_to_ground() {
    for bytes in [b"\x1bXab\x1b\\x", b"\x1b^ab\x1b\\x", b"\x1b_ab\x1b\\x"] {
        assert_eq!(parse(bytes), [Seen::Esc(ST), ascii("x")], "{bytes:?}");
    }
}

#[test]
fn string_states_recover_on_8bit_st() {
    assert_eq!(
        parse("\x1bPq#0\u{9c}x".as_bytes()),
        [Seen::DcsEnd(None), ascii("x")]
    );
    assert_eq!(parse("\x1b_ab\u{9c}x".as_bytes()), [ascii("x")]);
}

#[test]
fn raw_8bit_st_is_not_a_terminator() {
    assert_eq!(parse(b"\x1b_ab\x9cx\x1b\\y"), [Seen::Esc(ST), ascii("y")]);
}

const DECRQSS: DcsId = DcsId::Decrqss;

#[test]
fn decrqss_data_is_collected_to_its_st() {
    assert_eq!(
        parse(b"\x1bP$q\"q\x1b\\"),
        [
            Seen::DcsEnd(Some((DECRQSS, "\"q".to_string()))),
            Seen::Esc(ST)
        ]
    );
    assert_eq!(
        parse("\x1bP$q m\u{9c}".as_bytes()),
        [Seen::DcsEnd(Some((DECRQSS, " m".to_string())))]
    );
}

#[test]
fn decrqss_cancelled_or_broken_off_is_not_applied() {
    assert_eq!(parse(b"\x1bP$qm\x18x"), [Seen::DcsEnd(None), ascii("x")]);
    // A C1 control leaves the string without its end; the next DCS starts
    // afresh.
    assert_eq!(
        parse("\x1bP$qm\u{85}\x1bP$qr\x1b\\".as_bytes()),
        [
            Seen::Execute('\u{85}'),
            Seen::DcsEnd(Some((DECRQSS, "r".to_string()))),
            Seen::Esc(ST)
        ]
    );
}

#[test]
fn dcs_over_the_limit_is_dropped_whole() {
    let mut bytes = b"\x1bP$q".to_vec();
    bytes.extend(std::iter::repeat_n(b'x', PAYLOAD_LIMIT + 1));
    bytes.extend_from_slice(b"\x1b\\");
    assert_eq!(parse(&bytes), [Seen::DcsEnd(None), Seen::Esc(ST)]);
}

#[test]
fn a_stop_ends_the_read_after_the_action() {
    let mut parser = Parser::new();
    let mut seen = 0;
    let bytes = b"ab\x1b[mcd\x1b[me";
    let read = parser.advance(bytes, |action| {
        if matches!(action, Action::Csi { .. }) {
            seen += 1;
            return Flow::Stop;
        }
        Flow::Continue
    });
    assert_eq!((read, seen), (5, 1));
}
