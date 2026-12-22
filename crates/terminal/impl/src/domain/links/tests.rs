//! The rules of what is a link: the page's detection, ported case for case,
//! and the terminal's cells it is read from.

use keepdeck_vt::{LineNo, VtEmulator};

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
                LinkKind::Reference => "reference",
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

/// An app that refers to its jobs by `job-` and a number.
fn named(text: &str) -> Vec<Range<usize>> {
    text.match_indices("job-")
        .map(|(from, _)| from..run(text, from + 4, |ch| ch.is_ascii_digit()))
        .filter(|name| name.len() > 4)
        .collect()
}

/// The links in line `line` of `em`'s text, and in the lines it goes on
/// from and into.
fn in_line(em: &mut VtEmulator, line: u64) -> Vec<Found> {
    let cols = em.view().cols();
    around(em, LineNo(line), cols, named)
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

// ---- across a program's own wrap ----

/// A path a program 10 wide wrapped itself with a hanging indent of two —
/// as an agent's tree output — between two lines of text.
fn hard_wrapped() -> VtEmulator {
    screen(
        10,
        6,
        b"before it\r\n/aa/bb/ccc\r\n  dd/ee/ff\r\n  gg.ts\r\nafter all",
    )
}

/// The one link found from line `line`: where it starts and ends, and
/// where it leads.
fn one(em: &mut VtEmulator, line: u64) -> (TextPoint, TextPoint, String) {
    let found = in_line(em, line);
    assert_eq!(found.len(), 1, "{found:?}");
    let found = &found[0];
    (found.start, found.end, found.link.target.clone())
}

#[test]
fn a_path_a_program_wrapped_itself_is_one_link_from_any_of_its_lines() {
    let mut em = hard_wrapped();
    let whole = (point(1, 0), point(3, 7), "/aa/bb/cccdd/ee/ffgg.ts".into());
    for line in 1..=3 {
        assert_eq!(one(&mut em, line), whole, "from line {line}");
    }
    assert_eq!(in_line(&mut em, 0), [], "the line before is not in it");
    assert_eq!(in_line(&mut em, 4), [], "nor the line after");
}

#[test]
fn a_line_short_of_the_edge_is_wrapped_by_words_and_goes_on_into_none() {
    let mut em = screen(10, 3, b"see /a/b\r\n  /c/d.ts");
    assert_eq!(one(&mut em, 0), (point(0, 4), point(0, 8), "/a/b".into()));
    assert_eq!(
        one(&mut em, 1),
        (point(1, 2), point(1, 9), "/c/d.ts".into())
    );
}

#[test]
fn a_seam_needs_a_link_s_character_on_either_side() {
    let mut em = screen(10, 3, "/aa/bb/ccc\r\n  └ next.ts".as_bytes());
    assert_eq!(
        one(&mut em, 0),
        (point(0, 0), point(0, 10), "/aa/bb/ccc".into())
    );
    // Nor one a URL goes on in with no link's character.
    let mut em = screen(13, 3, b"https://a.b/c\r\n  $x");
    assert_eq!(one(&mut em, 0).2, "https://a.b/c");
    // Nor into one from a line that ends in none at the edge.
    let mut em = screen(14, 3, b"https://a.b/c$\r\n  d");
    assert_eq!(one(&mut em, 0).2, "https://a.b/c$");
}

#[test]
fn a_link_across_lines_holds_every_cell_between_its_ends() {
    let links = [Found {
        start: point(1, 4),
        end: point(3, 2),
        link: Link {
            kind: LinkKind::Path,
            target: "/x".into(),
        },
    }];
    let target = |line, col, pad| link_at(&links, point(line, col), pad).is_some();
    assert!(target(1, 4, 0));
    assert!(!target(1, 3, 0));
    assert!(target(1, 3, PAD));
    assert!(target(2, 0, 0), "a line between");
    assert!(target(3, 1, 0));
    assert!(!target(3, 2, 0));
    assert!(target(3, 2, PAD));
    assert!(!target(0, 9, PAD));
}

// ---- what the app refers to ----

/// Each link in line `line`: its kind and where it leads.
fn led(em: &mut VtEmulator, line: u64) -> Vec<(LinkKind, String)> {
    in_line(em, line)
        .into_iter()
        .map(|found| (found.link.kind, found.link.target))
        .collect()
}

fn reference(name: &str) -> (LinkKind, String) {
    (LinkKind::Reference, name.into())
}

#[test]
fn what_the_app_names_is_a_link_in_its_cells() {
    let mut em = screen(40, 2, "日本 (job-12), job-3".as_bytes());
    assert_eq!(led(&mut em, 0), [reference("job-12"), reference("job-3")]);
    let first = &in_line(&mut em, 0)[0];
    assert_eq!((first.start, first.end), (point(0, 6), point(0, 12)));
}

#[test]
fn a_name_in_a_path_or_a_url_is_theirs() {
    let mut em = screen(60, 2, b"docs/job-12.md https://a.b/job-3 job-4");
    let mut found = led(&mut em, 0);
    found.sort_by(|a, b| a.1.cmp(&b.1));
    assert_eq!(
        found,
        [
            (LinkKind::Path, "docs/job-12.md".into()),
            (LinkKind::Url, "https://a.b/job-3".into()),
            reference("job-4"),
        ]
    );
}

#[test]
fn a_name_the_screen_wraps_is_one() {
    let mut em = screen(10, 3, b"see the job-1234 now");
    let found = in_line(&mut em, 0);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].link.target, "job-1234");
    assert_eq!((found[0].start, found[0].end), (point(0, 8), point(0, 16)));
}

#[test]
fn a_name_is_never_read_across_a_program_s_own_wrap() {
    // Words below: the name ended with its line.
    let mut em = screen(10, 3, b"see job-12\r\n  and more");
    assert_eq!(led(&mut em, 0), [reference("job-12")]);
    // A digit below: job-12, or job-1234 cut in two. No link is better than
    // a wrong one, from either line.
    let mut em = screen(10, 3, b"see job-12\r\n  34 files");
    assert_eq!(led(&mut em, 0), []);
    assert_eq!(led(&mut em, 1), []);
    // One earlier in the line is whole.
    let mut em = screen(12, 3, b"job-7 and 12\r\n  34 files");
    assert_eq!(led(&mut em, 0), [reference("job-7")]);
}

#[test]
fn a_name_is_read_where_the_terminal_itself_goes_on() {
    let piece = |line, text: &str, continues| Piece {
        line: LineNo(line),
        text: text.into(),
        filled: text.len() as u32,
        continues,
        indent: 0,
    };
    let pieces = [
        piece(0, "see job-12", false),
        piece(1, "34 now job-5", true),
        piece(2, "6 files", false),
    ];
    let joined: String = pieces.iter().map(|piece| piece.text.as_str()).collect();
    let found: Vec<&str> = references(&pieces, &[0, 10, 22], &joined, named)
        .iter()
        .map(|name| &joined[name.start..name.end])
        .collect();
    assert_eq!(found, ["job-1234"], "and none at the program's wrap");
}
