//! The rules of what is a link: the page's detection, ported case for case,
//! and the terminal's cells it is read from.

use std::ops::ControlFlow;

use keepdeck_vt::{LineNo, Toward, VtEmulator};

use super::*;
use crate::domain::screen_for_tests::screen;

/// Each link in `text`: its kind and its text.
fn kinds(text: &str) -> Vec<String> {
    detect(text)
        .iter()
        .map(|link| {
            let kind = match link.kind {
                LinkKind::Url => "url",
                LinkKind::Path => "path",
            };
            format!("{kind}:{}", &text[link.start..link.end])
        })
        .collect()
}

// ---- URLs ----

#[test]
fn an_http_s_url_is_a_link() {
    assert_eq!(
        kinds("see https://github.com/o/r/issues/1"),
        ["url:https://github.com/o/r/issues/1"]
    );
}

#[test]
fn a_url_ends_before_the_punctuation_that_ends_a_sentence() {
    let text = "open https://example.com.";
    let links = detect(text);
    assert_eq!(&text[links[0].start..links[0].end], "https://example.com");
    assert_eq!(links[0].kind, LinkKind::Url);
}

#[test]
fn a_url_s_path_is_not_a_path_too() {
    assert_eq!(
        kinds("https://github.com/a/b.ts"),
        ["url:https://github.com/a/b.ts"]
    );
}

// ---- paths ----

#[test]
fn an_absolute_path_is_a_link() {
    assert_eq!(
        kinds("at /Users/me/proj/main.rs done"),
        ["path:/Users/me/proj/main.rs"]
    );
}

#[test]
fn an_absolute_path_needs_no_extension() {
    assert_eq!(kinds("cd /usr/local/bin"), ["path:/usr/local/bin"]);
}

#[test]
fn a_path_from_here_up_or_home_is_a_link() {
    assert_eq!(kinds("./src/a.ts"), ["path:./src/a.ts"]);
    assert_eq!(kinds("../pkg/b.rs"), ["path:../pkg/b.rs"]);
    assert_eq!(kinds("~/notes/todo.md"), ["path:~/notes/todo.md"]);
}

#[test]
fn a_relative_path_with_an_extension_is_a_link() {
    assert_eq!(
        kinds("edit src/app/main.tsx now"),
        ["path:src/app/main.tsx"]
    );
}

#[test]
fn a_path_keeps_its_line_and_column() {
    assert_eq!(kinds("error in src/foo.ts:42:7"), ["path:src/foo.ts:42:7"]);
    assert_eq!(kinds("/a/b/x.go:10"), ["path:/a/b/x.go:10"]);
}

#[test]
fn a_relative_token_with_no_extension_is_no_link() {
    assert_eq!(detect("either and/or, n/a here"), []);
}

#[test]
fn a_line_holds_several_links() {
    assert_eq!(
        kinds("see https://x.com and /tmp/log.txt"),
        ["url:https://x.com", "path:/tmp/log.txt"]
    );
}

// ---- where a link leads ----

#[test]
fn a_path_leads_to_its_file_without_its_line_and_column() {
    assert_eq!(target(LinkKind::Path, "/a/b/x.ts:9:2"), "/a/b/x.ts");
    assert_eq!(target(LinkKind::Path, "src/foo.ts:42"), "src/foo.ts");
    assert_eq!(target(LinkKind::Path, "~/notes.md"), "~/notes.md");
    assert_eq!(target(LinkKind::Path, "a/b.ts"), "a/b.ts");
    // A URL leads where it says.
    assert_eq!(
        target(LinkKind::Url, "https://x.dev:8080"),
        "https://x.dev:8080"
    );
}

// ---- in the terminal's cells ----

/// The links in line `line` of `em`'s text.
fn in_line(em: &mut VtEmulator, line: u64) -> Vec<Found> {
    let mut found = Vec::new();
    em.scan(LineNo(line), Toward::Newer, |at, text| {
        found = in_text(at, text);
        ControlFlow::Break(())
    });
    found
}

fn point(line: u64, col: u32) -> TextPoint {
    TextPoint {
        line: LineNo(line),
        col,
    }
}

#[test]
fn a_link_in_the_text_is_counted_in_cells() {
    // Two wide characters and a space before it.
    let mut em = screen(40, 2, "日本 https://x.dev/a then".as_bytes());
    let found = in_line(&mut em, 0);
    assert_eq!(
        found,
        [Found {
            start: point(0, 5),
            end: point(0, 20),
            link: Link {
                kind: LinkKind::Url,
                target: "https://x.dev/a".into(),
            },
        }]
    );
}

#[test]
fn a_link_the_screen_wraps_is_one_link() {
    // 10 wide: the path takes the line's first two rows.
    let mut em = screen(10, 3, b"cat /var/log/system.log");
    let found = in_line(&mut em, 0);
    assert_eq!(found.len(), 1);
    assert_eq!((found[0].start, found[0].end), (point(0, 4), point(0, 23)));
    assert_eq!(found[0].link.target, "/var/log/system.log");
}

#[test]
fn a_web_hyperlink_is_the_run_of_cells_written_under_it() {
    let bytes =
        "ab\x1b]8;;https://x.dev\x1b\\link\x1b]8;;\x1b\\ \x1b]8;;file:///etc\x1b\\f\x1b]8;;\x1b\\";
    let em = screen(20, 2, bytes.as_bytes());
    let view = em.view();
    let row = view.rows(0..1).next().expect("a row");
    assert_eq!(
        hyperlinks(&row),
        [Found {
            start: point(0, 2),
            end: point(0, 6),
            link: Link {
                kind: LinkKind::Url,
                target: "https://x.dev".into(),
            },
        }],
        "a file:// hyperlink is none"
    );
}

#[test]
fn the_link_under_a_cell_is_exact_and_a_click_s_forgives_a_cell() {
    let link = |start, end, target: &str| Found {
        start: point(0, start),
        end: point(0, end),
        link: Link {
            kind: LinkKind::Url,
            target: target.into(),
        },
    };
    let links = [link(2, 5, "a"), link(6, 9, "b")];
    let target =
        |col, pad| link_at(&links, point(0, col), pad).map(|found| found.link.target.as_str());
    assert_eq!(target(2, 0), Some("a"));
    assert_eq!(target(4, 0), Some("a"));
    assert_eq!(target(5, 0), None, "the end is not the link's");
    assert_eq!(target(1, 0), None);
    // With a cell of slack: the cells either side.
    assert_eq!(target(1, PAD), Some("a"));
    assert_eq!(target(5, PAD), Some("a"));
    assert_eq!(target(0, PAD), None);
    // One exactly under the cell wins over one near it.
    assert_eq!(target(6, PAD), Some("b"));
    // Another line's is none.
    assert_eq!(link_at(&links, point(1, 3), PAD), None);
}
