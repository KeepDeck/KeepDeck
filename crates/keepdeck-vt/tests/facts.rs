//! What the program reports about itself (OSC 0/1/2, 7, 133 and 52), queued
//! as facts the caller takes, and how an OSC ends.

use keepdeck_vt::{Clipboard, Fact, LineNo, ProgramStatus, PromptMark, VtEmulator};

use crate::support::{emulator, feed, row_text};

fn facts_of(bytes: &[u8]) -> Vec<Fact> {
    let mut em = emulator(10, 3, 5);
    feed(&mut em, bytes);
    em.take_facts()
}

fn title(text: &str) -> Fact {
    Fact::Title(text.to_string())
}

fn icon_name(text: &str) -> Fact {
    Fact::IconName(text.to_string())
}

fn prompt(mark: PromptMark, line: u64, col: usize) -> Fact {
    Fact::Prompt {
        mark,
        line: LineNo(line),
        col,
    }
}

fn set(bytes: &[u8]) -> Fact {
    Fact::Clipboard(Clipboard::Set(bytes.to_vec()))
}

#[test]
fn osc_0_and_2_give_title_fact() {
    assert!(facts_of(b"\x1b]0;one\x07").contains(&title("one")));
    assert_eq!(facts_of(b"\x1b]2;two\x07"), [title("two")]);
}

#[test]
fn osc_0_gives_title_and_icon_name() {
    assert_eq!(
        facts_of(b"\x1b]0;both\x07"),
        [title("both"), icon_name("both")]
    );
}

#[test]
fn osc_1_gives_icon_name_only() {
    assert_eq!(facts_of(b"\x1b]1;icon\x07"), [icon_name("icon")]);
}

#[test]
fn osc_7_gives_cwd_fact() {
    assert_eq!(
        facts_of(b"\x1b]7;file://host/Users/me\x1b\\"),
        [Fact::Cwd("file://host/Users/me".to_string())]
    );
}

#[test]
fn program_status_survives_split_writes_and_keeps_only_lifecycle_fields() {
    let mut em = emulator(10, 3, 5);
    for byte in b"\x1b]7501;app=build:state=blocked:id=test/ui:kind=question:progress=42:msg=YWJj\x1b\\\x1b]7501;state=clear\x07" {
        feed(&mut em, &[*byte]);
    }
    assert_eq!(
        em.take_facts(),
        [
            Fact::ProgramStatus(ProgramStatus {
                state: "blocked".into(),
                app: Some("build".into()),
                id: Some("test/ui".into()),
                reason: Some("question".into()),
                progress: Some(42),
            }),
            Fact::ProgramStatus(ProgramStatus {
                state: "clear".into(),
                app: None,
                id: None,
                reason: None,
                progress: None,
            }),
        ]
    );
    assert!(em.take_responses().is_empty());
}

#[test]
fn invalid_program_reports_cannot_become_root_status() {
    for data in [
        "state=finished",
        "app=build",
        "state=working:state=done",
        "state=done:id=",
        "state=done:id=a//b",
        "state=working:progress=101",
        "state=done:kind=permission",
        "state=idle:app=123456789012345678901234567890123",
        "state=idle:app=a:app=b",
    ] {
        assert!(
            facts_of(format!("\x1b]7501;{data}\x07").as_bytes()).is_empty(),
            "{data}"
        );
    }
}

#[test]
fn program_status_query_answers_in_kind_without_a_report() {
    let mut em = emulator(10, 3, 5);
    let queries = b"\x1b]7501;?\x07\x1b]7501;?\x1b\\";
    feed(&mut em, queries);
    assert!(em.take_facts().is_empty());
    assert_eq!(em.take_responses(), queries);
}

#[test]
fn osc_133_marks_give_prompt_facts_with_line_and_col() {
    // Two lines of history by then: the cursor's row is line 3.
    let facts = facts_of(b"1\r\n2\r\n3\r\n\x1b]133;A\x07$ \x1b]133;B\x07ls\r\n\x1b]133;C\x07");
    assert_eq!(
        facts,
        [
            prompt(PromptMark::PromptStart, 3, 0),
            prompt(PromptMark::InputStart, 3, 2),
            prompt(PromptMark::OutputStart, 4, 0),
        ]
    );
}

#[test]
fn a_prompt_mark_on_a_wrapped_row_names_its_line_and_cell() {
    // `abcdefghijkl` takes two rows of ten: the mark on the second row is
    // in line 0, at cell 12.
    assert_eq!(
        facts_of(b"abcdefghijkl\x1b]133;B\x07"),
        [prompt(PromptMark::InputStart, 0, 12)]
    );
}

#[test]
fn osc_133_d_with_exit_code() {
    assert_eq!(
        facts_of(b"\x1b]133;D;2\x07\x1b]133;D\x07\x1b]133;D;x\x07"),
        [
            prompt(PromptMark::CommandEnd { exit: Some(2) }, 0, 0),
            prompt(PromptMark::CommandEnd { exit: None }, 0, 0),
            prompt(PromptMark::CommandEnd { exit: None }, 0, 0),
        ]
    );
}

#[test]
fn osc_133_options_are_ignored() {
    assert_eq!(
        facts_of(b"\x1b]133;A;cl=m\x07\x1b]133;D;0;aid=7\x07\x1b]133;P;k=i\x07\x1b]133;AB\x07"),
        [
            prompt(PromptMark::PromptStart, 0, 0),
            prompt(PromptMark::CommandEnd { exit: Some(0) }, 0, 0),
        ]
    );
}

#[test]
fn osc_52_set_decodes_base64() {
    assert_eq!(
        facts_of(b"\x1b]52;c;aGVs bG8=\x07\x1b]52;;\x07"),
        [set(b"hello"), set(b"")]
    );
}

#[test]
fn osc_52_query_gives_query_fact_and_no_reply() {
    let mut em = emulator(10, 3, 5);
    feed(&mut em, b"\x1b]52;c;?\x07");
    assert_eq!(em.take_facts(), [Fact::Clipboard(Clipboard::Query)]);
    assert!(em.take_responses().is_empty());
}

#[test]
fn osc_52_invalid_base64_gives_nothing() {
    assert_eq!(facts_of(b"\x1b]52;c;a*b\x07\x1b]52;c;aGVsb\x07"), []);
}

#[test]
fn osc_52_without_data_gives_nothing() {
    assert_eq!(facts_of(b"\x1b]52;aGk=\x07\x1b]52\x07"), []);
}

#[test]
fn bel_ending_osc_dispatches_it() {
    assert_eq!(facts_of(b"\x1b]2;bel\x07x"), [title("bel")]);
}

#[test]
fn esc_ends_osc_and_starts_next_sequence() {
    let mut em = emulator(10, 3, 5);
    feed(&mut em, b"ab\x1b]2;esc\x1b[1Gx");
    assert_eq!(em.take_facts(), [title("esc")]);
    assert_eq!(row_text(&em, 0), "xb", "the ESC began a CSI");
}

#[test]
fn c1_code_point_inside_osc_aborts_it() {
    let mut em = emulator(10, 3, 5);
    feed(&mut em, "\x1b]2;gone\u{84}x\x07".as_bytes());
    assert_eq!(em.take_facts(), []);
    assert_eq!(row_text(&em, 1), "x", "IND executed and the rest printed");
}

#[test]
fn osc_of_2_kib_applies() {
    let text = "t".repeat(2048);
    let bytes = format!("\x1b]2;{text}\x07");
    assert_eq!(facts_of(bytes.as_bytes()), [title(&text)]);
}

#[test]
fn osc_past_payload_limit_is_dropped_whole() {
    let mut bytes = b"\x1b]2;".to_vec();
    bytes.resize(bytes.len() + 10_000_001, b't');
    bytes.extend_from_slice(b"\x07\x1b]2;next\x07");
    assert_eq!(facts_of(&bytes), [title("next")]);
}

#[test]
fn unhandled_osc_id_is_not_collected() {
    let mut em = emulator(10, 3, 5);
    let mut bytes = b"\x1b]1337;File=inline=1:".to_vec();
    bytes.resize(bytes.len() + 20_000_000, b'A');
    bytes.extend_from_slice(b"\x07\x1b]2;after\x07x");
    feed(&mut em, &bytes);
    assert_eq!(em.take_facts(), [title("after")]);
    assert_eq!(row_text(&em, 0), "x");
}

#[test]
fn can_aborts_osc() {
    assert_eq!(facts_of(b"\x1b]2;gone\x18\x1b]2;sub\x1a"), []);
}

#[test]
fn take_facts_drains_in_order() {
    let mut em: VtEmulator = emulator(10, 3, 5);
    feed(&mut em, b"\x1b]2;a\x07\x1b]7;b\x07\x1b]1;c\x07");
    assert_eq!(
        em.take_facts(),
        [title("a"), Fact::Cwd("b".to_string()), icon_name("c")]
    );
    assert_eq!(em.take_facts(), []);
}
