use keepdeck_vt::{Clipboard, Fact};

use super::*;

fn title(name: &str) -> Fact {
    Fact::Title(name.to_string())
}

#[test]
fn of_a_pieces_titles_only_the_last_goes_out() {
    let mut last = None;
    let titles: Vec<Fact> = (0..1000).map(|n| title(&format!("{n}"))).collect();
    assert_eq!(told(&mut last, titles), [title("999")]);
    assert_eq!(last.as_deref(), Some("999"));
}

#[test]
fn a_title_the_terminal_has_already_goes_out_no_more() {
    let mut last = None;
    assert_eq!(told(&mut last, vec![title("make")]), [title("make")]);
    assert_eq!(told(&mut last, vec![title("make")]), []);
    assert_eq!(
        told(&mut last, vec![title("test"), title("make")]),
        [],
        "the piece ends with the name it has"
    );
    assert_eq!(told(&mut last, vec![title("test")]), [title("test")]);
    assert_eq!(last.as_deref(), Some("test"));
}

#[test]
fn every_other_report_goes_out_as_read_around_the_title() {
    let mut last = None;
    let cwd = Fact::Cwd("file:///tmp".into());
    let icon = Fact::IconName("icon".into());
    let clipboard = Fact::Clipboard(Clipboard::Query);
    let facts = vec![
        title("one"),
        cwd.clone(),
        title("two"),
        icon.clone(),
        clipboard.clone(),
    ];
    assert_eq!(
        told(&mut last, facts),
        [cwd.clone(), title("two"), icon.clone(), clipboard.clone()]
    );
    assert_eq!(
        told(&mut last, vec![cwd.clone(), icon.clone()]),
        [cwd, icon],
        "no title: the last one stands"
    );
    assert_eq!(last.as_deref(), Some("two"));
}
