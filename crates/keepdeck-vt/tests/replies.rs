//! Replies to the program's queries, as xterm 5.5 answers them under
//! KeepDeck's options (and as the browser terminal answers a colour query) —
//! but DECRQM 2027, which the screen keeps set: the edges a reader looks for.

use keepdeck_vt::{CursorShape, Palette, Setup, VtEmulator};

use crate::support::{
    bytes, emulator, feed, fixture_header, fixture_rows, flag, number, screen, text, unhex, PALETTE,
};

/// What `bytes` make the emulator answer.
fn replies(em: &mut VtEmulator, bytes: &[u8]) -> Vec<u8> {
    em.take_responses();
    feed(em, bytes);
    em.take_responses()
}

fn answer(bytes: &[u8]) -> String {
    let mut em = emulator(10, 5, 0);
    String::from_utf8(replies(&mut em, bytes)).unwrap()
}

/// The 16-bit `rgb:` form of a colour: each byte twice.
fn rgb(colour: [u8; 3]) -> String {
    let [r, g, b] = colour;
    format!("rgb:{r:02x}{r:02x}/{g:02x}{g:02x}/{b:02x}{b:02x}")
}

#[test]
fn da1_and_da2_answer_as_xterm() {
    assert_eq!(answer(b"\x1b[c\x1b[0c"), "\x1b[?1;2c\x1b[?1;2c");
    assert_eq!(answer(b"\x1b[>c\x1b[>0c"), "\x1b[>0;276;0c\x1b[>0;276;0c");
}

#[test]
fn da1_with_nonzero_param_answers_nothing() {
    assert_eq!(answer(b"\x1b[1c\x1b[>1c"), "");
}

#[test]
fn dsr_answers_status_and_cursor() {
    assert_eq!(answer(b"\x1b[3;4H\x1b[6n\x1b[5n"), "\x1b[3;4R\x1b[0n");
}

#[test]
fn decxcpr_answers_with_its_prefix_and_other_private_dsr_nothing() {
    assert_eq!(answer(b"\x1b[2;3H\x1b[?6n\x1b[?5n\x1b[?15n"), "\x1b[?2;3R");
}

#[test]
fn cpr_ignores_origin_mode() {
    assert_eq!(answer(b"\x1b[2;4r\x1b[?6h\x1b[2;3H\x1b[6n"), "\x1b[3;3R");
}

#[test]
fn cpr_at_the_pending_wrap_column_reports_past_the_last() {
    assert_eq!(answer(b"0123456789\x1b[6n"), "\x1b[1;11R");
}

#[test]
fn decrqm_ansi_modes_follow_xterm_s_table() {
    // 2 (KAM) is permanently reset, 12 (SRM) permanently set, 4 is IRM, and
    // a mode xterm does not know is 0.
    assert_eq!(
        answer(b"\x1b[2$p\x1b[4$p\x1b[4h\x1b[4$p\x1b[12$p\x1b[99$p"),
        "\x1b[2;4$y\x1b[4;2$y\x1b[4;1$y\x1b[12;3$y\x1b[99;0$y"
    );
}

#[test]
fn decrqm_private_modes_follow_xterm_s_table() {
    let cases: &[(&[u8], &str)] = &[
        (b"\x1b[?1h\x1b[?1$p", "\x1b[?1;1$y"),
        (b"\x1b[?3$p", "\x1b[?3;0$y"),
        (b"\x1b[?8$p", "\x1b[?8;3$y"),
        (
            b"\x1b[?9h\x1b[?9$p\x1b[?1000$p",
            "\x1b[?9;1$y\x1b[?1000;2$y",
        ),
        (b"\x1b[?1002h\x1b[?1002$p", "\x1b[?1002;1$y"),
        (b"\x1b[?1003h\x1b[?1003$p", "\x1b[?1003;1$y"),
        (b"\x1b[?12$p\x1b[?12l\x1b[?12$p", "\x1b[?12;1$y\x1b[?12;2$y"),
        (b"\x1b[?25l\x1b[?25$p", "\x1b[?25;2$y"),
        (b"\x1b[?45h\x1b[?45$p", "\x1b[?45;1$y"),
        (b"\x1b=\x1b[?66$p", "\x1b[?66;1$y"),
        (
            b"\x1b[?67$p\x1b[?1005$p\x1b[?1015$p",
            "\x1b[?67;4$y\x1b[?1005;4$y\x1b[?1015;4$y",
        ),
        (
            b"\x1b[?1006h\x1b[?1006$p\x1b[?1016$p",
            "\x1b[?1006;1$y\x1b[?1016;2$y",
        ),
        (b"\x1b[?1016h\x1b[?1016$p", "\x1b[?1016;1$y"),
        (b"\x1b[?1048$p", "\x1b[?1048;1$y"),
        (
            b"\x1b[?47$p\x1b[?1049h\x1b[?47$p\x1b[?1047$p",
            "\x1b[?47;2$y\x1b[?47;1$y\x1b[?1047;1$y",
        ),
        (b"\x1b[?$p", "\x1b[?0;0$y"),
    ];
    for (query, reply) in cases {
        assert_eq!(
            answer(query),
            *reply,
            "{:?}",
            String::from_utf8_lossy(query)
        );
    }
}

#[test]
fn decrqm_2026_is_not_recognized_as_in_xterm() {
    assert_eq!(answer(b"\x1b[?2026h\x1b[?2026$p"), "\x1b[?2026;0$y");
}

#[test]
fn decrqm_2027_is_permanently_set_whatever_the_program_says() {
    // Not xterm's answer: the screen lays text out by grapheme cluster,
    // whatever it is told, so a program that asks measures by cluster too.
    assert_eq!(
        answer(b"\x1b[?2027$p\x1b[?2027l\x1b[?2027$p\x1b[?2027h\x1b[?2027$p"),
        "\x1b[?2027;3$y".repeat(3)
    );
}

#[test]
fn xtwinops_answers_nothing() {
    for query in [
        &b"\x1b[18t"[..],
        b"\x1b[14t",
        b"\x1b[16t",
        b"\x1b[22;0t",
        b"\x1b[t",
    ] {
        assert_eq!(answer(query), "");
    }
}

#[test]
fn decrqss_answers_each_setting() {
    assert_eq!(answer(b"\x1b[1\"q\x1bP$q\"q\x1b\\"), "\x1bP1$r1\"q\x1b\\");
    assert_eq!(answer(b"\x1bP$q\"p\x1b\\"), "\x1bP1$r61;1\"p\x1b\\");
    assert_eq!(answer(b"\x1b[2;4r\x1bP$qr\x1b\\"), "\x1bP1$r2;4r\x1b\\");
    assert_eq!(answer(b"\x1b[1;31m\x1bP$qm\x1b\\"), "\x1bP1$r0m\x1b\\");
    assert_eq!(answer(b"\x1b[3 q\x1bP$q q\x1b\\"), "\x1bP1$r3 q\x1b\\");
    assert_eq!(answer(b"\x1bP$qx\x1b\\"), "\x1bP0$r\x1b\\");
}

#[test]
fn start_up_probes_are_silent_and_change_nothing() {
    let probes: &[&[u8]] = &[
        b"\x1b[>0q",
        b"\x1b[?u",
        b"\x1b[>1u",
        b"\x1b[<u",
        b"\x1b[>4;2m",
        b"\x1b[=c",
        b"\x1bP+q544e\x1b\\",
    ];
    for probe in probes {
        let mut em = screen(10, 5, 0, b"\x1b[2;3Hab\x1b7\x1b[H");
        assert_eq!(replies(&mut em, probe), b"", "{probe:?}");
        assert_eq!(
            replies(&mut em, b"\x1b[6n\x1bP$qm\x1b\\x"),
            b"\x1b[1;1R\x1bP1$r0m\x1b\\",
            "{probe:?}"
        );
        let cell = em.view().row(0).cells()[0].clone();
        assert!(!cell.flags().bold() && !cell.flags().faint(), "{probe:?}");
    }
}

#[test]
fn osc_11_query_reports_background_in_16_bit_rgb() {
    assert_eq!(
        answer(b"\x1b]11;?\x07"),
        format!("\x1b]11;{}\x1b\\", rgb(PALETTE.background))
    );
}

#[test]
fn osc_10_and_12_report_foreground_and_cursor_and_specs_run_on() {
    assert_eq!(
        answer(b"\x1b]10;?;?\x1b\\\x1b]12;?\x1b\\"),
        format!(
            "\x1b]10;{}\x1b\\\x1b]11;{}\x1b\\\x1b]12;{}\x1b\\",
            rgb(PALETTE.foreground),
            rgb(PALETTE.background),
            rgb(PALETTE.cursor)
        )
    );
}

#[test]
fn osc_4_set_then_query_reports_new_colour() {
    assert_eq!(
        answer(b"\x1b]4;1;?;200;rgb:12/34/56;200;?\x1b\\"),
        format!(
            "\x1b]4;1;{}\x1b\\\x1b]4;200;rgb:1212/3434/5656\x1b\\",
            rgb(PALETTE.ansi[1])
        )
    );
}

#[test]
fn osc_4_skips_bad_indices_and_specs() {
    assert_eq!(answer(b"\x1b]4;256;?;x;?;1;nope;01;?\x1b\\"), {
        format!("\x1b]4;1;{}\x1b\\", rgb(PALETTE.ansi[1]))
    });
}

#[test]
fn osc_rgb_spec_scales_and_hash_spec_shifts() {
    assert_eq!(
        answer(b"\x1b]10;rgb:8/8/8\x1b\\\x1b]10;?\x1b\\\x1b]10;#888\x1b\\\x1b]10;?\x1b\\"),
        "\x1b]10;rgb:8888/8888/8888\x1b\\\x1b]10;rgb:8080/8080/8080\x1b\\"
    );
}

#[test]
fn osc_104_restores_base() {
    let mut em = emulator(10, 5, 0);
    feed(&mut em, b"\x1b]4;1;#ffffff;2;#ffffff;3;#ffffff\x1b\\");
    feed(&mut em, b"\x1b]104;1;3\x1b\\");
    let colors = em.view().colors();
    assert_eq!(colors.indexed(1), PALETTE.ansi[1]);
    assert_eq!(colors.indexed(2), [255; 3]);
    assert_eq!(colors.indexed(3), PALETTE.ansi[3]);
    feed(&mut em, b"\x1b]10;#fff\x1b\\\x1b]104\x1b\\");
    let colors = em.view().colors();
    assert_eq!(colors.indexed(2), PALETTE.ansi[2]);
    assert_eq!(
        colors.foreground(),
        [0xf0; 3],
        "104 leaves the special ones"
    );
}

#[test]
fn osc_110_to_112_restore_the_special_colours() {
    let mut em = emulator(10, 5, 0);
    feed(
        &mut em,
        b"\x1b]10;#fff\x07\x1b]11;#fff\x07\x1b]12;#fff\x07\x1b]4;5;#fff\x07",
    );
    feed(&mut em, b"\x1b]110\x07\x1b]111\x07\x1b]112\x07");
    let colors = em.view().colors();
    assert_eq!(colors.foreground(), PALETTE.foreground);
    assert_eq!(colors.background(), PALETTE.background);
    assert_eq!(colors.cursor(), PALETTE.cursor);
    assert_eq!(
        colors.indexed(5),
        [0xf0; 3],
        "110-112 leave the indexed ones"
    );
}

#[test]
fn palette_overrides_survive_ris() {
    let mut em = emulator(10, 5, 0);
    feed(&mut em, b"\x1b]11;#102030\x1b\\\x1b]4;7;#405060\x1b\\\x1bc");
    let colors = em.view().colors();
    assert_eq!(colors.background(), [0x10, 0x20, 0x30]);
    assert_eq!(colors.indexed(7), [0x40, 0x50, 0x60]);
}

#[test]
fn decscusr_sets_shape_and_blink() {
    let cases: &[(&[u8], CursorShape, &str)] = &[
        (b"\x1b[0 q", CursorShape::Block, "1"),
        (b"\x1b[2 q", CursorShape::Block, "2"),
        (b"\x1b[3 q", CursorShape::Underline, "1"),
        (b"\x1b[4 q", CursorShape::Underline, "2"),
        (b"\x1b[5 q", CursorShape::Bar, "1"),
        (b"\x1b[6 q", CursorShape::Bar, "2"),
    ];
    for (bytes, shape, blink) in cases {
        let mut em = emulator(10, 5, 0);
        let reply = replies(&mut em, &[*bytes, b"\x1b[?12$p"].concat());
        assert_eq!(em.view().cursor().shape, *shape, "{bytes:?}");
        assert_eq!(reply, format!("\x1b[?12;{blink}$y").as_bytes(), "{bytes:?}");
    }
    // Other values keep the shape and set the blink by parity.
    let mut em = screen(10, 5, 0, b"\x1b[5 q");
    assert_eq!(replies(&mut em, b"\x1b[8 q\x1b[?12$p"), b"\x1b[?12;2$y");
    assert_eq!(em.view().cursor().shape, CursorShape::Bar);
}

#[test]
fn decset_12_sets_blink() {
    assert_eq!(
        answer(b"\x1b[?12l\x1b[?12$p\x1b[?12h\x1b[?12$p"),
        "\x1b[?12;2$y\x1b[?12;1$y"
    );
}

#[test]
fn cursor_blink_survives_ris() {
    assert_eq!(answer(b"\x1b[?12l\x1bc\x1b[?12$p"), "\x1b[?12;2$y");
    assert_eq!(answer(b"\x1b[4 q\x1bc\x1bP$q q\x1b\\"), "\x1bP1$r4 q\x1b\\");
}

/// A colour of the fixture's header, six hex digits.
fn header_rgb(value: &serde_json::Value) -> [u8; 3] {
    let rgb = unhex(text(value));
    [rgb[0], rgb[1], rgb[2]]
}

/// The emulator the fixture's header describes: today's pane options and
/// its theme as the base palette.
fn pane(header: &serde_json::Value) -> VtEmulator {
    let ansi: Vec<[u8; 3]> = header["ansi"]
        .as_array()
        .expect("sixteen colours")
        .iter()
        .map(header_rgb)
        .collect();
    VtEmulator::new(Setup {
        cols: number(&header["cols"]),
        rows: number(&header["rows"]),
        scrollback: number(&header["scrollback"]),
        palette: Palette {
            foreground: header_rgb(&header["foreground"]),
            background: header_rgb(&header["background"]),
            cursor: header_rgb(&header["cursor"]),
            ansi: ansi.try_into().expect("sixteen colours"),
        },
        new_line_mode: flag(&header["convertEol"]),
        cursor_blink: flag(&header["cursorBlink"]),
    })
}

#[test]
fn replies_match_xterm_byte_for_byte() {
    const FIXTURE: &str = include_str!("conformance/replies.json");
    let header = fixture_header(FIXTURE);
    let rows = fixture_rows(FIXTURE);
    assert!(rows.len() > 500, "the table was read");
    for row in rows {
        let mut em = pane(&header);
        feed(&mut em, &unhex(text(&row["setup"])));
        em.set_focused(flag(&row["focused"]));
        em.take_responses();
        feed(&mut em, &unhex(text(&row["query"])));
        for focused in row["focus"].as_array().expect("focus moves") {
            em.set_focused(flag(focused));
        }
        let replies = em.take_responses();
        let expected = bytes(&row["reply"]).unwrap_or_default();
        assert_eq!(
            replies,
            expected,
            "{}: {:?} against {:?}",
            row["id"],
            String::from_utf8_lossy(&replies),
            String::from_utf8_lossy(&expected)
        );
    }
}
