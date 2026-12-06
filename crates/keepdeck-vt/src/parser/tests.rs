use super::{ident, Action, Parser, OSC_PAYLOAD_LIMIT};

/// An action, owned, for comparing.
#[derive(Debug, PartialEq)]
enum Seen {
    Print(String),
    Execute(char),
    Csi(u32, Vec<i32>, Vec<Vec<i32>>),
    Esc(u32),
    DcsEnd,
    Osc(Option<(u32, String)>),
}

fn parse_chunks(chunks: &[&[u8]]) -> Vec<Seen> {
    let mut parser = Parser::new();
    let mut seen = Vec::new();
    for chunk in chunks {
        parser.advance(chunk, |action| {
            seen.push(match action {
                Action::Print(chars) => Seen::Print(chars.iter().collect()),
                Action::Execute(c) => Seen::Execute(c),
                Action::Csi { ident, params } => Seen::Csi(
                    ident,
                    params.iter().collect(),
                    (0..params.len()).map(|i| params.sub(i).to_vec()).collect(),
                ),
                Action::Esc { ident } => Seen::Esc(ident),
                Action::DcsUnhook => Seen::DcsEnd,
                Action::OscEnd(osc) => Seen::Osc(osc.map(|osc| (osc.id, osc.data.to_string()))),
            });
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

fn csi(ident: u32, params: &[i32]) -> Seen {
    Seen::Csi(ident, params.to_vec(), vec![Vec::new(); params.len()])
}

const ST: u32 = ident(b"", b'\\');

#[test]
fn prints_ascii_and_utf8_as_one_run() {
    assert_eq!(parse("ab€😀".as_bytes()), [print("ab€😀")]);
}

#[test]
fn print_run_ends_at_a_control_and_at_chunk_end() {
    assert_eq!(
        parse_chunks(&[b"a\r\nb", b"c"]),
        [
            print("a"),
            Seen::Execute('\r'),
            Seen::Execute('\n'),
            print("b"),
            print("c")
        ]
    );
}

#[test]
fn del_is_ignored_in_ground() {
    assert_eq!(parse(b"a\x7fb"), [print("a"), print("b")]);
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
    assert_eq!(parse("\x1b[1é2m".as_bytes()), [print("2m")]);
    assert_eq!(parse("\x1bé1".as_bytes()), [print("1")]);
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
        [osc(2, "t"), print("x")]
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
    assert_eq!(parse(b"\x1b]999;x\x07a"), [Seen::Osc(None), print("a")]);
}

#[test]
fn osc_without_payload_applies_with_no_data() {
    assert_eq!(parse(b"\x1b]8\x07"), [Seen::Osc(Some((8, String::new())))]);
}

#[test]
fn osc_cancelled_is_not_applied() {
    assert_eq!(parse(b"\x1b]0;t\x18a"), [Seen::Osc(None), print("a")]);
}

#[test]
fn osc_over_the_limit_is_dropped_whole() {
    let mut bytes = b"\x1b]0;".to_vec();
    bytes.extend(std::iter::repeat_n(b'x', OSC_PAYLOAD_LIMIT));
    bytes.push(0x07);
    assert_eq!(
        parse(&bytes),
        [Seen::Osc(Some((0, "x".repeat(OSC_PAYLOAD_LIMIT))))]
    );
    bytes.insert(4, b'x');
    assert_eq!(parse(&bytes), [Seen::Osc(None)]);
}

#[test]
fn dcs_body_is_eaten_and_st_returns_to_ground() {
    assert_eq!(
        parse(b"\x1bP1$qm\x1b\\x"),
        [Seen::DcsEnd, Seen::Esc(ST), print("x")]
    );
}

#[test]
fn sos_pm_apc_bodies_are_eaten_and_st_returns_to_ground() {
    for bytes in [b"\x1bXab\x1b\\x", b"\x1b^ab\x1b\\x", b"\x1b_ab\x1b\\x"] {
        assert_eq!(parse(bytes), [Seen::Esc(ST), print("x")], "{bytes:?}");
    }
}

#[test]
fn string_states_recover_on_8bit_st() {
    assert_eq!(
        parse("\x1bPq#0\u{9c}x".as_bytes()),
        [Seen::DcsEnd, print("x")]
    );
    assert_eq!(parse("\x1b_ab\u{9c}x".as_bytes()), [print("x")]);
}

#[test]
fn raw_8bit_st_is_not_a_terminator() {
    assert_eq!(parse(b"\x1b_ab\x9cx\x1b\\y"), [Seen::Esc(ST), print("y")]);
}
