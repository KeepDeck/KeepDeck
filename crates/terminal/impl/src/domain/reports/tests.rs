use keepdeck_vt::{Clipboard, Fact};

use super::*;

fn title(name: &str) -> Fact {
    Fact::Title(name.to_string())
}

/// What goes out: `facts`, each handed out.
fn out(facts: &[Fact]) -> Vec<Report> {
    facts.iter().cloned().map(Report::Out).collect()
}

#[test]
fn of_a_pieces_titles_only_the_last_goes_out() {
    let mut last = None;
    let titles: Vec<Fact> = (0..1000).map(|n| title(&format!("{n}"))).collect();
    assert_eq!(told(&mut last, titles), out(&[title("999")]));
    assert_eq!(last.as_deref(), Some("999"));
}

#[test]
fn a_title_the_terminal_has_already_goes_out_no_more() {
    let mut last = None;
    assert_eq!(told(&mut last, vec![title("make")]), out(&[title("make")]));
    assert_eq!(told(&mut last, vec![title("make")]), []);
    assert_eq!(
        told(&mut last, vec![title("test"), title("make")]),
        [],
        "the piece ends with the name it has"
    );
    assert_eq!(told(&mut last, vec![title("test")]), out(&[title("test")]));
    assert_eq!(last.as_deref(), Some("test"));
}

#[test]
fn every_other_report_goes_out_as_read_around_the_title() {
    let mut last = None;
    let cwd = Fact::Cwd("file:///tmp".into());
    let icon = Fact::IconName("icon".into());
    let facts = vec![title("one"), cwd.clone(), title("two"), icon.clone()];
    assert_eq!(
        told(&mut last, facts),
        out(&[cwd.clone(), title("two"), icon.clone()])
    );
    assert_eq!(
        told(&mut last, vec![cwd.clone(), icon.clone()]),
        out(&[cwd, icon]),
        "no title: the last one stands"
    );
    assert_eq!(last.as_deref(), Some("two"));
}

#[test]
fn a_clipboard_write_goes_on_the_clipboard_in_its_place_and_never_out() {
    let mut last = None;
    let cwd = Fact::Cwd("file:///tmp".into());
    let facts = vec![
        Fact::Clipboard(Clipboard::Set(b"first".to_vec())),
        cwd.clone(),
        Fact::Clipboard(Clipboard::Query),
        Fact::Clipboard(Clipboard::Set(vec![0xff, 0xfe])),
        Fact::Clipboard(Clipboard::Set(Vec::new())),
        Fact::Clipboard(Clipboard::Set(b"second".to_vec())),
    ];
    assert_eq!(
        told(&mut last, facts),
        [
            Report::Clipboard("first".into()),
            Report::Out(cwd),
            Report::Clipboard("second".into()),
        ],
        "a read, bytes not UTF-8 and no bytes put nothing there"
    );
}
