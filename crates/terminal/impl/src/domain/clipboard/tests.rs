//! The clipboard's rules, on what keepdeck-vt read from real bytes.

use std::ops::ControlFlow;

use keepdeck_vt::{Fact, LineNo, Palette, Setup, Toward, VtEmulator};

use super::*;

fn emulator(cols: usize, rows: usize) -> VtEmulator {
    VtEmulator::new(Setup {
        cols,
        rows,
        scrollback: 1000,
        palette: Palette {
            foreground: [255; 3],
            background: [0; 3],
            cursor: [255; 3],
            ansi: [[128; 3]; 16],
        },
        new_line_mode: false,
        cursor_blink: false,
    })
}

/// Gives the emulator every byte, however many it takes a call.
fn feed(em: &mut VtEmulator, mut bytes: &[u8]) {
    while !bytes.is_empty() {
        let taken = em.process(bytes).unwrap_or(bytes.len());
        bytes = &bytes[taken..];
    }
}

/// What a copy of the whole buffer `bytes` leave on a screen of `cols` ×
/// `rows` holds, once their frame closed: its lines from the first, read
/// toward newer ones.
fn copied(cols: usize, rows: usize, bytes: &[u8]) -> Option<Clip> {
    let mut em = emulator(cols, rows);
    feed(&mut em, bytes);
    em.close_frame();
    let mut text = Text::default();
    em.scan(LineNo(0), Toward::Newer, |_, line| {
        text.push(line);
        ControlFlow::Continue(())
    });
    text.done()
}

fn clip(text: &str, lines: u32) -> Option<Clip> {
    Some(Clip {
        text: text.to_string(),
        lines,
    })
}

#[test]
fn a_program_writes_the_clipboard_with_text_and_never_reads_it() {
    let set = |bytes: &[u8]| keepdeck_vt::Clipboard::Set(bytes.to_vec());
    assert_eq!(osc52(set("héllo".as_bytes())), Some("héllo".to_string()));
    assert_eq!(osc52(set(&[0x68, 0xff, 0x69])), None, "not UTF-8");
    assert_eq!(osc52(set(b"")), None, "no text");
    assert_eq!(osc52(keepdeck_vt::Clipboard::Query), None, "a read");
}

#[test]
fn an_osc_52_write_as_the_emulator_reads_it() {
    let mut em = emulator(20, 4);
    feed(&mut em, b"\x1b]52;c;aGVsbG8=\x07\x1b]52;c;?\x07");
    let texts: Vec<_> = em
        .take_facts()
        .into_iter()
        .filter_map(|fact| match fact {
            Fact::Clipboard(request) => Some(osc52(request)),
            _ => None,
        })
        .collect();
    assert_eq!(texts, [Some("hello".to_string()), None]);
}

#[test]
fn a_copy_joins_the_lines_and_trims_each_ones_end() {
    assert_eq!(
        copied(20, 6, b"one   \r\ntwo \r\n  three"),
        clip("one\ntwo\n  three", 3)
    );
}

#[test]
fn a_line_kept_in_pieces_is_copied_whole() {
    // 4 × 256 cells and a tail, pushed off the screen: the history keeps its
    // first 256 rows as one line, and its last row as a piece continuing it.
    let long = "x".repeat(4 * 256);
    let bytes = format!("P\r\n{long}tail\r\nQ\r\nR\r\nS\r\nT");
    assert_eq!(
        copied(4, 3, bytes.as_bytes()),
        clip(&format!("P\n{long}tail\nQ\nR\nS\nT"), 6)
    );
}

#[test]
fn empty_lines_at_the_end_are_no_text_and_the_others_are_kept() {
    assert_eq!(
        copied(10, 8, b"\r\n\r\na\r\n  \r\nb\r\n\r\n"),
        clip("\n\na\n\nb", 5)
    );
    assert_eq!(copied(10, 4, b""), None, "an empty screen");
    assert_eq!(copied(10, 4, b"   \r\n  "), None, "spaces only");
}

#[test]
fn a_copy_counts_its_bytes_as_utf_8() {
    let copy = copied(10, 2, "é€".as_bytes()).expect("text");
    assert_eq!((copy.lines, copy.bytes()), (1, 5));
}

#[test]
fn a_copy_tells_the_page_its_lines_and_bytes_or_nothing() {
    let copy = copied(10, 2, "é€\r\nx".as_bytes()).expect("text");
    assert_eq!(
        serde_json::to_value(copy.copied()).expect("it writes"),
        serde_json::json!({ "kind": "text", "lines": 2, "bytes": 7 })
    );
    assert_eq!(
        serde_json::to_value(Copied::Nothing).expect("it writes"),
        serde_json::json!({ "kind": "nothing" })
    );
}

/// The person's paste of `text`, never submitted.
fn pasted(text: &str) -> PasteboardNext {
    PasteboardNext::Paste(Input::Paste {
        text: text.into(),
        submit: false,
        by: Writer::Person,
    })
}

#[test]
fn a_paste_of_the_pasteboard_is_its_text_else_its_images_path_else_nothing() {
    let text = |found: Option<&str>| pasteboard(PasteboardRead::Text(found.map(Into::into)));
    let image = |found: Option<&str>| pasteboard(PasteboardRead::ImageFile(found.map(Into::into)));
    assert_eq!(text(Some("ls -la")), pasted("ls -la"), "the text wins");
    assert_eq!(text(Some("")), PasteboardNext::ReadImageFile);
    assert_eq!(text(None), PasteboardNext::ReadImageFile);
    assert_eq!(image(Some("/tmp/shot.png")), pasted("/tmp/shot.png"));
    assert_eq!(image(Some("")), PasteboardNext::Nothing);
    assert_eq!(image(None), PasteboardNext::Nothing);
}
