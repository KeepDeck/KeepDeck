//! Mouse reports and wheel turns, as xterm 5.5 decides them.

use keepdeck_vt::{Mods, MouseAction, MouseButton, MouseEvent, VtEmulator, Wheel};

use crate::support::{bytes, emulator, feed, fixture_rows, flag, number, text, unhex};

fn event(col: usize, row: usize, button: MouseButton, action: MouseAction) -> MouseEvent {
    MouseEvent {
        col,
        row,
        x: 0,
        y: 0,
        button,
        action,
        mods: Mods::default(),
    }
}

fn press(col: usize, row: usize) -> MouseEvent {
    event(col, row, MouseButton::Left, MouseAction::Down)
}

fn wheel_up(col: usize, row: usize) -> MouseEvent {
    event(col, row, MouseButton::Wheel, MouseAction::Up)
}

fn after(cols: usize, rows: usize, scrollback: usize, bytes: &[u8]) -> VtEmulator {
    let mut em = emulator(cols, rows, scrollback);
    feed(&mut em, bytes);
    em
}

#[test]
fn default_encoding_drops_coordinates_over_223() {
    let mut em = after(300, 10, 0, b"\x1b[?1000h");
    assert_eq!(
        em.report_mouse(&press(222, 0)),
        Some(b"\x1b[M \xff!".to_vec())
    );
    assert_eq!(
        em.report_mouse(&press(223, 0)),
        None,
        "224 + 32 is past a byte"
    );
}

#[test]
fn default_encoding_is_raw_bytes() {
    let mut em = after(200, 10, 0, b"\x1b[?1000h");
    // Column 150 is 151 + 32 = 0xB7: one byte, not UTF-8's C2 B7.
    assert_eq!(
        em.report_mouse(&press(150, 2)),
        Some(b"\x1b[M \xb7#".to_vec())
    );
}

#[test]
fn move_is_deduplicated() {
    let mut em = after(80, 24, 0, b"\x1b[?1003h\x1b[?1006h");
    let moved = event(5, 5, MouseButton::None, MouseAction::Move);
    assert_eq!(em.report_mouse(&moved), Some(b"\x1b[<35;6;6M".to_vec()));
    assert_eq!(em.report_mouse(&moved), None, "the same place again");
    let shifted = MouseEvent {
        mods: Mods {
            shift: true,
            ..Mods::default()
        },
        ..moved
    };
    assert_eq!(em.report_mouse(&shifted), Some(b"\x1b[<39;6;6M".to_vec()));
    let elsewhere = event(6, 5, MouseButton::None, MouseAction::Move);
    assert!(em.report_mouse(&elsewhere).is_some());
}

#[test]
fn a_move_dropped_by_default_s_range_is_still_remembered() {
    // xterm keeps the last event once the protocol passes it, even when
    // DEFAULT then drops the report.
    let mut em = after(300, 10, 0, b"\x1b[?1003h");
    let far = event(250, 0, MouseButton::None, MouseAction::Move);
    assert_eq!(em.report_mouse(&far), None);
    feed(&mut em, b"\x1b[?1006h");
    assert_eq!(em.report_mouse(&far), None, "the same move as the last");
}

#[test]
fn out_of_range_is_dropped() {
    let mut em = after(80, 24, 0, b"\x1b[?1000h\x1b[?1006h");
    assert_eq!(em.report_mouse(&press(80, 0)), None);
    assert_eq!(em.report_mouse(&press(0, 24)), None);
    assert_eq!(
        em.report_mouse(&press(79, 23)),
        Some(b"\x1b[<0;80;24M".to_vec())
    );
}

#[test]
fn x10_reports_only_presses() {
    let mut em = after(80, 24, 0, b"\x1b[?9h");
    let ctrl_press = MouseEvent {
        mods: Mods {
            ctrl: true,
            ..Mods::default()
        },
        ..press(0, 0)
    };
    assert_eq!(
        em.report_mouse(&ctrl_press),
        Some(b"\x1b[M !!".to_vec()),
        "no modifiers"
    );
    let release = event(0, 0, MouseButton::Left, MouseAction::Up);
    assert_eq!(em.report_mouse(&release), None);
    assert_eq!(em.report_mouse(&wheel_up(0, 0)), None);
    let drag = event(1, 0, MouseButton::Left, MouseAction::Move);
    assert_eq!(em.report_mouse(&drag), None);
}

#[test]
fn sgr_release_uses_m() {
    let mut em = after(80, 24, 0, b"\x1b[?1000h\x1b[?1006h");
    let release = event(2, 3, MouseButton::Right, MouseAction::Up);
    assert_eq!(em.report_mouse(&release), Some(b"\x1b[<2;3;4m".to_vec()));
    feed(&mut em, b"\x1b[?1006l");
    assert_eq!(
        em.report_mouse(&release),
        Some(b"\x1b[M##$".to_vec()),
        "DEFAULT reports a release as button 3"
    );
}

#[test]
fn ris_forgets_last_event() {
    let mut em = after(80, 24, 0, b"\x1b[?1003h\x1b[?1006h");
    let moved = event(5, 5, MouseButton::None, MouseAction::Move);
    assert!(em.report_mouse(&moved).is_some());
    feed(&mut em, b"\x1b[?1000h\x1b[?1003h");
    assert_eq!(em.report_mouse(&moved), None, "a protocol change keeps it");
    feed(&mut em, b"\x1bc\x1b[?1003h\x1b[?1006h");
    assert!(em.report_mouse(&moved).is_some(), "RIS forgets it");
}

#[test]
fn alt_wheel_without_tracking_sends_arrows() {
    let mut em = after(80, 24, 1000, b"\x1b[?1049h");
    assert_eq!(
        em.wheel(&wheel_up(0, 0), 3),
        Wheel::Send(b"\x1b[A\x1b[A\x1b[A".to_vec())
    );
    let down = event(0, 0, MouseButton::Wheel, MouseAction::Down);
    assert_eq!(em.wheel(&down, 1), Wheel::Send(b"\x1b[B".to_vec()));
}

#[test]
fn alt_wheel_under_decckm_sends_ss3() {
    let mut em = after(80, 24, 1000, b"\x1b[?1049h\x1b[?1h");
    assert_eq!(
        em.wheel(&wheel_up(0, 0), 2),
        Wheel::Send(b"\x1bOA\x1bOA".to_vec())
    );
}

#[test]
fn x10_wheel_in_alt_sends_arrows() {
    let mut em = after(80, 24, 1000, b"\x1b[?1049h\x1b[?9h");
    assert_eq!(
        em.wheel(&wheel_up(0, 0), 1),
        Wheel::Send(b"\x1b[A".to_vec())
    );
}

#[test]
fn tracking_wheel_sends_one_report() {
    let mut em = after(80, 24, 1000, b"\x1b[?1000h\x1b[?1006h");
    assert_eq!(
        em.wheel(&wheel_up(4, 2), 3),
        Wheel::Send(b"\x1b[<64;5;3M".to_vec())
    );
    let down = event(4, 2, MouseButton::Wheel, MouseAction::Down);
    assert_eq!(em.wheel(&down, 1), Wheel::Send(b"\x1b[<65;5;3M".to_vec()));
    assert_eq!(
        em.wheel(&wheel_up(80, 2), 1),
        Wheel::Nothing,
        "a dropped report"
    );
}

#[test]
fn main_wheel_scrolls_the_view() {
    let mut em = after(80, 24, 1000, b"");
    assert_eq!(em.wheel(&wheel_up(0, 0), 3), Wheel::ScrollView);
    let mut em = after(80, 24, 1000, b"\x1b[?9h");
    assert_eq!(em.wheel(&wheel_up(0, 0), 3), Wheel::ScrollView);
}

#[test]
fn zero_scrollback_main_wheel_sends_arrows() {
    let mut em = after(80, 24, 0, b"");
    assert_eq!(
        em.wheel(&wheel_up(0, 0), 1),
        Wheel::Send(b"\x1b[A".to_vec())
    );
}

#[test]
fn shift_wheel_does_nothing() {
    // xterm reads no vertical scroll with Shift held: no report, no arrows,
    // no scroll of the view.
    let shifted = MouseEvent {
        mods: Mods {
            shift: true,
            ..Mods::default()
        },
        ..wheel_up(4, 2)
    };
    for (scrollback, setup) in [
        (0, &b"\x1b[?1000h\x1b[?1006h"[..]),
        (0, b"\x1b[?1049h"),
        (1000, b""),
    ] {
        let mut em = after(80, 24, scrollback, setup);
        assert_eq!(em.wheel(&shifted, 3), Wheel::Nothing, "{setup:?}");
    }
}

#[test]
fn a_turn_of_no_whole_line_reports_nothing_and_sends_no_arrows() {
    let mut em = after(80, 24, 0, b"\x1b[?1049h");
    assert_eq!(em.wheel(&wheel_up(0, 0), 0), Wheel::Nothing);
    let mut em = after(80, 24, 0, b"\x1b[?1000h");
    assert_eq!(em.wheel(&wheel_up(0, 0), 0), Wheel::Nothing);
    let mut em = after(80, 24, 1000, b"\x1b[?1000h\x1b[?1006h");
    assert_eq!(
        em.wheel(&wheel_up(0, 0), 0),
        Wheel::Nothing,
        "tracked over a history"
    );
}

#[test]
fn a_turn_of_no_whole_line_scrolls_a_view_with_history() {
    // xterm's viewport scrolls by the turn's pixels: a trackpad's part of a
    // line moves the view too.
    let mut em = after(80, 24, 1000, b"");
    assert_eq!(em.wheel(&wheel_up(0, 0), 0), Wheel::ScrollView);
    let down = event(0, 0, MouseButton::Wheel, MouseAction::Down);
    assert_eq!(em.wheel(&down, 0), Wheel::ScrollView);
    let shifted = MouseEvent {
        mods: Mods {
            shift: true,
            ..Mods::default()
        },
        ..wheel_up(0, 0)
    };
    assert_eq!(em.wheel(&shifted, 0), Wheel::Nothing, "not with Shift");
}

/// The DECSET that turns on xterm's protocol or encoding `name`.
fn decset(name: &str) -> &'static [u8] {
    match name {
        "NONE" | "DEFAULT" => b"",
        "X10" => b"\x1b[?9h",
        "VT200" => b"\x1b[?1000h",
        "DRAG" => b"\x1b[?1002h",
        "ANY" => b"\x1b[?1003h",
        "SGR" => b"\x1b[?1006h",
        "SGR_PIXELS" => b"\x1b[?1016h",
        _ => panic!("no such protocol or encoding: {name}"),
    }
}

fn button(name: &str) -> MouseButton {
    match name {
        "left" => MouseButton::Left,
        "middle" => MouseButton::Middle,
        "right" => MouseButton::Right,
        "none" => MouseButton::None,
        "wheel" => MouseButton::Wheel,
        _ => panic!("no such button: {name}"),
    }
}

fn action(name: &str) -> MouseAction {
    match name {
        "up" => MouseAction::Up,
        "down" => MouseAction::Down,
        "move" => MouseAction::Move,
        _ => panic!("no such action: {name}"),
    }
}

fn mouse_event(json: &serde_json::Value) -> MouseEvent {
    let pixel = |key: &str| u32::try_from(number(&json[key])).expect("a pixel");
    MouseEvent {
        col: number(&json["col"]),
        row: number(&json["row"]),
        x: pixel("x"),
        y: pixel("y"),
        button: button(text(&json["button"])),
        action: action(text(&json["action"])),
        mods: Mods {
            shift: json["shift"].as_bool().unwrap_or(false),
            alt: json["alt"].as_bool().unwrap_or(false),
            ctrl: json["ctrl"].as_bool().unwrap_or(false),
            meta: false,
        },
    }
}

fn wheel_result(json: &serde_json::Value) -> Wheel {
    match json.as_str() {
        Some("scrollView") => Wheel::ScrollView,
        Some("nothing") => Wheel::Nothing,
        _ => Wheel::Send(unhex(text(&json["send"]))),
    }
}

#[test]
fn mouse_matches_xterm() {
    let rows = fixture_rows(include_str!("conformance/mouse.json"));
    let (mut reports, mut wheels) = (0, 0);
    for row in rows {
        let protocol = text(&row["protocol"]);
        let encoding = text(&row["encoding"]);
        let modes = [decset(protocol), decset(encoding)].concat();
        if text(&row["kind"]) == "report" {
            let mut em = after(number(&row["cols"]), number(&row["rows"]), 0, &modes);
            for (at, step) in row["events"].as_array().expect("events").iter().enumerate() {
                let sent = em.report_mouse(&mouse_event(&step["event"]));
                assert_eq!(
                    sent,
                    bytes(&step["bytes"]),
                    "{protocol} {encoding}, event {at}: {step}"
                );
                reports += 1;
            }
        } else {
            let mut setup = Vec::new();
            if flag(&row["alt"]) {
                setup.extend_from_slice(b"\x1b[?1049h");
            }
            if flag(&row["decckm"]) {
                setup.extend_from_slice(b"\x1b[?1h");
            }
            setup.extend_from_slice(&modes);
            let mut em = after(80, 24, number(&row["scrollback"]), &setup);
            let turn = MouseEvent {
                x: 40,
                y: 38,
                mods: Mods {
                    shift: flag(&row["shift"]),
                    alt: flag(&row["option"]),
                    ..Mods::default()
                },
                ..event(4, 2, MouseButton::Wheel, action(text(&row["action"])))
            };
            let lines = u32::try_from(number(&row["lines"])).expect("lines");
            assert_eq!(
                em.wheel(&turn, lines),
                wheel_result(&row["result"]),
                "{row}"
            );
            wheels += 1;
        }
    }
    assert!(
        reports > 6_000 && wheels >= 2160,
        "the table was read: {reports}, {wheels}"
    );
}
