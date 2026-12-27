//! The rules of what is a link: the page's detection, ported case for case,
//! and the terminal's cells it is read from.

use std::ops::ControlFlow;

use keepdeck_vt::{LineNo, RowId, Toward, VtEmulator};

use super::*;
use crate::domain::display::Drawn;
use crate::domain::frame::Viewport;
use crate::domain::gesture::CssPoint;
use crate::domain::pointer::Place;
use crate::domain::screen_for_tests::{drawn, feed, moment, screen, METRICS};
use crate::domain::under::{LinkRead, Moment, Untold};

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
        kinds("/a httphttp xhttp://bad https://a/?p=/b /c http://d"),
        ["path:/a", "url:https://a/?p=/b", "path:/c", "url:http://d"]
    );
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

/// An app that refers to its jobs by `job-` and a number, but for one in a
/// word with a scheme in it.
fn named(text: &str) -> Vec<Range<usize>> {
    let word = |from: usize| {
        let start = text[..from].rfind(' ').map_or(0, |at| at + 1);
        text[start..].split(' ').next().unwrap_or_default()
    };
    text.match_indices("job-")
        .map(|(from, _)| from..run(text, from + 4, |ch| ch.is_ascii_digit()))
        .filter(|name| name.len() > 4 && !word(name.start).contains("://"))
        .collect()
}

/// The links found from the cells of line `line` of `em`'s text, all of it
/// shown, each once.
fn in_line(em: &mut VtEmulator, line: u64) -> Vec<Found> {
    let cols = em.view().cols();
    let rows = em.view().held();
    let of: Vec<u64> = em.view().rows(0..rows).map(|row| row.id.line.0).collect();
    let rows = (0..rows).filter(|&row| of[row] == line);
    let cells = rows.flat_map(|row| (0..cols).map(move |col| (row, col)));
    once(cells.filter_map(|(row, col)| on_cell(em, row, col, 0)))
}

/// `found`, each once.
fn once(found: impl Iterator<Item = Found>) -> Vec<Found> {
    found.fold(Vec::new(), |mut links, found| {
        if !links.contains(&found) {
            links.push(found);
        }
        links
    })
}

/// The link on cell `col` of row `row` of `em`, all of it shown: the one under
/// a pointer there, or with `pad` the one a click there opens.
fn on_cell(em: &mut VtEmulator, row: usize, col: usize, pad: u32) -> Option<Found> {
    let cols = em.view().cols() as u16;
    let rows = em.view().held() as u16;
    let drawn = drawn(em, cols, rows, Viewport::Bottom, METRICS);
    // A cell is 4 points wide, a row 5 tall.
    let at = CssPoint {
        x: col as f64 * 4.0 + 1.0,
        y: row as f64 * 5.0 + 1.0,
    };
    let place = Place::of(&drawn, at)?;
    let mut read = match pad {
        0 => LinkRead::over(&drawn, &place, named),
        _ => LinkRead::near(&drawn, &place, named),
    };
    let told = read.step(em, moment(&drawn)).expect("read");
    told.map(|told| told.found)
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
    let on = |cell| hyperlink_at(&row, cell).expect("not too long");
    assert_eq!(
        once((0..20).filter_map(on)),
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
    // `a` on cells 2 to 4 and `b` on 6 to 8, each a web page's.
    let link = |host: &str| format!("\x1b]8;;https://{host}\x1b\\xxx\x1b]8;;\x1b\\");
    let mut em = screen(20, 2, format!("  {} {}", link("a"), link("b")).as_bytes());
    let mut on = |row, col, pad| {
        let found = on_cell(&mut em, row, col, pad)?;
        found.link.target.strip_prefix("https://").map(String::from)
    };
    let mut target = |col, pad| on(0, col, pad);
    let a = || Some("a".to_string());
    let b = || Some("b".to_string());
    assert_eq!(target(2, 0), a());
    assert_eq!(target(4, 0), a());
    assert_eq!(target(5, 0), None, "the end is not the link's");
    assert_eq!(target(1, 0), None);
    // With a cell of slack: the cells either side.
    assert_eq!(target(1, PAD), a());
    assert_eq!(target(5, PAD), a());
    assert_eq!(target(0, PAD), None);
    // One exactly under the cell wins over one near it.
    assert_eq!(target(6, PAD), b());
    // Another line's is none.
    assert_eq!(on(1, 3, PAD), None);
}

/// The address `start` made `len` bytes long. A width in `format!` goes no
/// further than `u16::MAX`, short of [`LONGEST`].
fn sized(start: &str, len: usize) -> String {
    start.to_owned() + &"x".repeat(len - start.len())
}

#[test]
fn a_link_with_an_address_too_long_opens_nothing_not_even_its_text() {
    // The text is a link too, of 12 cells: its last character is wide.
    let text = "https://a.界";
    let web = |len: usize| sized("https://x.dev/", len);
    let file = |len: usize| sized("file:///etc/", len);
    let most = web(LONGEST);
    let cases = [
        (most.clone(), Some(most.as_str())),
        (web(LONGEST + 1), None),
        (file(20), Some(text)),
        (file(LONGEST), Some(text)),
        (file(LONGEST + 1), None),
    ];
    for (uri, opens) in cases {
        let bytes = format!("\x1b]8;;{uri}\x1b\\{text}\x1b]8;;\x1b\\");
        let mut em = screen(20, 2, bytes.as_bytes());
        // On each of its cells, and a click a cell past them too.
        let over = (0..12).map(|col| (col, 0));
        for (col, pad) in over.chain((0..13).map(|col| (col, PAD))) {
            let found = on_cell(&mut em, 0, col, pad).map(|found| found.link.target);
            let (scheme, len) = (&uri[..5], uri.len());
            assert!(
                found.as_deref() == opens,
                "{scheme} of {len} bytes, cell {col}, slack {pad}"
            );
        }
    }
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
fn an_address_that_starts_a_line_goes_on_from_none_before_it() {
    // The first line fills the 18 columns to the edge.
    for scheme in ["https", "http"] {
        for indent in [0, 2] {
            let lower = format!("{scheme}://b.com");
            let bytes = format!("https://a.com/1234\r\n{:indent$}{lower}", "");
            let mut em = screen(18, 3, bytes.as_bytes());
            let upper = (point(0, 0), point(0, 18), "https://a.com/1234".into());
            assert_eq!(one(&mut em, 0), upper, "above {lower}, indent {indent}");
            let (start, end) = (indent as u32, (indent + lower.len()) as u32);
            let own = (point(1, start), point(1, end), lower);
            assert_eq!(one(&mut em, 1), own, "indent {indent}");
        }
    }
    // The scheme's name alone is a path's as any other.
    let mut em = screen(10, 3, b"/aa/bb/ccc\r\n  http/x.ts");
    let path = (point(0, 0), point(1, 11), "/aa/bb/ccchttp/x.ts".into());
    assert_eq!(one(&mut em, 1), path);
}

#[test]
fn a_list_s_item_is_no_rest_of_the_address_before_it() {
    // The first line fills the 18 columns to the edge.
    for upper in ["https://a.com/1234", "https://a.com/?to="] {
        for indent in [0, 2] {
            let bytes = format!("{upper}\r\n{:indent$}- item", "");
            let mut em = screen(18, 3, bytes.as_bytes());
            let alone = (point(0, 0), point(0, 18), upper.into());
            assert_eq!(one(&mut em, 0), alone, "indent {indent}");
            for pad in [0, PAD] {
                let last = on_cell(&mut em, 0, 17, pad).map(|found| found.link.target);
                assert_eq!(last.as_deref(), Some(upper), "indent {indent}, slack {pad}");
                for col in 0..indent + 2 {
                    let item = on_cell(&mut em, 1, col, pad);
                    assert_eq!(item, None, "indent {indent}, cell {col}, slack {pad}");
                }
            }
        }
    }
    // A hyphen alone is a link's as any other, and so is one the screen wraps.
    let wraps = [
        ("https://a.com/1234\r\n-5 item", "https://a.com/1234-5"),
        ("https://a.com/1234- item", "https://a.com/1234-"),
    ];
    for (bytes, whole) in wraps {
        let mut em = screen(18, 3, bytes.as_bytes());
        assert_eq!(one(&mut em, 0).2, whole);
    }
}

#[test]
fn an_address_goes_on_past_a_comma_that_starts_the_next_line() {
    // The first line fills the 15 columns to the edge.
    let whole = "https://a.com/x,/etc/passwd";
    assert_eq!(kinds(whole), [format!("url:{whole}")]);
    for indent in [0, 2] {
        let bytes = format!("https://a.com/x\r\n{:indent$},/etc/passwd", "");
        let mut em = screen(15, 3, bytes.as_bytes());
        let ends = (point(0, 0), point(1, indent as u32 + 12), whole.into());
        for line in 0..=1 {
            assert_eq!(one(&mut em, line), ends, "line {line}, indent {indent}");
        }
        for (row, col) in [(0, 14), (1, indent), (1, indent + 1)] {
            let opens = on_cell(&mut em, row, col, PAD).map(|found| found.link.target);
            assert_eq!(opens.as_deref(), Some(whole), "row {row}, cell {col}");
        }
    }
}

#[test]
fn a_comma_between_two_links_leaves_each_its_own() {
    // The first line of each fills the screen to the edge.
    let (url, asks, path) = ("https://a.com/x", "https://a.com/?a=", "/aa/bb/ccc");
    let (other, file) = ("https://b.com", "/etc/passwd");
    let cases = [
        (format!("{url}\r\n, {file}"), url, file),
        (format!("{url},\r\n{file}"), url, file),
        (format!("{url}\r\n,{other}"), url, other),
        (format!("{asks}\r\n,{other}"), asks, other),
        (format!("{path}\r\n,{file}"), path, file),
    ];
    for (text, upper, lower) in cases {
        let cols = text.find('\r').expect("two lines");
        let mut em = screen(cols, 4, text.as_bytes());
        assert_eq!(one(&mut em, 0).2, upper, "{text:?}");
        assert_eq!(one(&mut em, 1).2, lower, "{text:?}");
    }
}

#[test]
fn what_is_left_of_an_address_whose_start_is_not_held_opens_nothing() {
    // The first line fills the 18 columns, and both are in the history.
    let bytes = b"https://a.com/1234\r\n,/etc/passwd /b/c\r\ny\r\nz";
    let mut em = screen(18, 2, bytes);
    let target = |em: &mut VtEmulator, row, col, pad| {
        let found = on_cell(em, row, col, pad);
        found.map(|found| found.link.target)
    };
    for pad in [0, PAD] {
        let whole = target(&mut em, 1, 1, pad);
        assert_eq!(whole.as_deref(), Some("https://a.com/1234,/etc/passwd"));
    }

    em.set_history_limit(1);
    assert_eq!(em.view().first(), LineNo(1), "the start left");
    for pad in [0, PAD] {
        for col in 0..12 {
            let rest = target(&mut em, 0, col, pad);
            assert_eq!(rest, None, "cell {col}, slack {pad}");
        }
        // Past a space it is no rest of anything.
        for col in 13..17 {
            let own = target(&mut em, 0, col, pad);
            assert_eq!(own.as_deref(), Some("/b/c"), "cell {col}, slack {pad}");
        }
    }
}

/// The first cell of a frame.
const CORNER: CssPoint = CssPoint { x: 1.0, y: 1.0 };

#[test]
fn an_address_ended_by_a_scheme_or_an_item_stands_on_the_rows_to_its_end() {
    // 8 columns: the first line fills them, and the second takes two rows, of
    // which the last is written anew once they are drawn.
    let cases = [
        ("  http:/xb", "/b", false, "the scheme ends on it"),
        ("  ,http:/xb", "//", false, "so does one past a comma"),
        (" http://b", "c", true, "the scheme ends before it"),
        ("$ http:/b", "c", true, "no scheme ends the address"),
        ("       -xb", " ", false, "the item's space is on it"),
        ("       ,xb", " ", false, "the comma's space is on it"),
    ];
    for (lower, anew, stands, why) in cases {
        let mut em = screen(8, 3, format!("http://a\r\n{lower}").as_bytes());
        let drawn = drawn(&mut em, 8, 3, Viewport::Bottom, METRICS);
        feed(&mut em, format!("\x1b[3;1H{anew}").as_bytes());
        let now = Moment {
            revision: drawn.source.revision + 1,
            ..moment(&drawn)
        };
        let place = Place::of(&drawn, CORNER).expect("the first row");
        let address = || "http://a".to_string();
        let expected = if stands {
            Ok(Some(address()))
        } else {
            Err(Untold::Changed)
        };
        for mut read in [
            LinkRead::over(&drawn, &place, named),
            LinkRead::near(&drawn, &place, named),
        ] {
            let told = read.step(&mut em, now);
            let target = told.map(|told| told.map(|told| told.found.link.target));
            assert_eq!(target, expected, "{why}");
        }
        let shown = on_cell(&mut em, 0, 0, 0).map(|found| found.link.target);
        assert_eq!(shown, Some(address()), "drawn anew: {why}");
    }
}

#[test]
fn an_address_ended_by_a_scheme_is_whole_in_a_frame_with_all_of_the_scheme() {
    // 8 columns, the second line's last row below the frame.
    for (lower, whole) in [(" http://b", true), ("  http://b", false)] {
        let mut em = screen(8, 3, format!("http://a\r\n{lower}").as_bytes());
        let top = RowId {
            line: LineNo(0),
            sub: 0,
        };
        let offset_px = 0.0;
        let drawn = drawn(&mut em, 8, 2, Viewport::At { top, offset_px }, METRICS);
        let place = Place::of(&drawn, CORNER).expect("the first row");
        let told = LinkRead::over(&drawn, &place, named).step(&mut em, moment(&drawn));
        let told = told.expect("read").expect("a link");
        assert_eq!(told.found.link.target, "http://a");
        assert_eq!(told.whole, whole, "above {lower:?}");
    }
}

#[test]
fn an_address_past_the_edge_of_a_view_narrower_than_the_screen_is_not_whole() {
    // The address takes cells 3 to 21 of a screen 40 wide, and `org` is written
    // over once the row is drawn: a view 19 wide has none of it. One 22 wide has
    // all of it, but not what ends it.
    let text = "xx https://example.org more";
    let on = (0, 3);
    let told = |target: &str, whole| Ok(Some((target.to_string(), whole)));
    for (cols, whole) in [(19, false), (22, false), (23, true)] {
        let mut em = screen(40, 3, text.as_bytes());
        let drawn = drawn(&mut em, cols, 3, Viewport::Bottom, METRICS);
        let org = told("https://example.org", whole);
        assert_eq!(read_on(&mut em, &drawn, on, 0), org, "{cols} wide");
        feed(&mut em, b"\x1b[1;20Hcom");
        let com = match cols {
            19 => told("https://example.com", false),
            _ => Err(Untold::Changed),
        };
        assert_eq!(read_on(&mut em, &drawn, on, 1), com, "{cols} wide");
    }
    // Erasing an unseen suffix must not authorize the shorter address,
    // even if the visible prefix now fills an entire row.
    for resize in [false, true] {
        let mut em = screen(40, 3, b"xx https://example.org/path");
        let drawn = drawn(&mut em, 22, 3, Viewport::Bottom, METRICS);
        feed(&mut em, b"\x1b[1;23H\x1b[K");
        if resize {
            em.resize(22, 3);
        } else {
            feed(&mut em, b"\x1b[3;1H\r\n");
        }
        let answer = read_on(&mut em, &drawn, on, u64::from(resize));
        assert_eq!(answer, told("https://example.org", false));
    }
    // The history's rows are laid out at the view's width: none is cut.
    let mut em = screen(40, 2, b"xx https://example.org\r\ny\r\nz\r\n");
    assert!(em.view().live() > LineNo(0), "in the history");
    let top = RowId {
        line: LineNo(0),
        sub: 0,
    };
    let offset_px = 0.0;
    let drawn = drawn(&mut em, 22, 2, Viewport::At { top, offset_px }, METRICS);
    let org = told("https://example.org", true);
    assert_eq!(read_on(&mut em, &drawn, on, 0), org);
}

#[test]
fn a_click_beside_a_link_takes_it_whatever_the_line_a_program_wrapped_into_became() {
    // 12 columns, both lines one word but for the bracket. The pointer on the
    // bracket, or on a name, which goes on in the word's line below.
    let cases = [
        (" http://a)xx", 9, Ok(Some("http://a".to_string()))),
        ("(x)job-1)abc", 4, Err(Untold::Changed)),
    ];
    for (text, col, opens) in cases {
        let mut em = screen(12, 3, format!("{text}\r\naa bb").as_bytes());
        let drawn = drawn(&mut em, 12, 3, Viewport::Bottom, METRICS);
        feed(&mut em, b"\x1b[2;1Hcc");
        let at = CssPoint {
            x: f64::from(col) * 4.0 + 1.0,
            y: 1.0,
        };
        let place = Place::of(&drawn, at).expect("the first row");
        let now = Moment {
            revision: drawn.source.revision + 1,
            ..moment(&drawn)
        };
        let told = LinkRead::near(&drawn, &place, named).step(&mut em, now);
        let told = told.map(|told| told.map(|told| told.found.link.target));
        assert_eq!(told, opens, "{text:?}, cell {col}");
    }
}

#[test]
fn an_address_in_another_s_value_goes_on_from_the_line_before() {
    for indent in [0, 2] {
        let bytes = format!("https://a.com/?to=\r\n{:indent$}https://b.com", "");
        let mut em = screen(18, 3, bytes.as_bytes());
        let end = point(1, indent as u32 + 13);
        let whole = (point(0, 0), end, "https://a.com/?to=https://b.com".into());
        for line in 0..=1 {
            assert_eq!(one(&mut em, line), whole, "line {line}, indent {indent}");
        }
    }
}

#[test]
fn an_address_the_screen_wraps_before_a_scheme_is_one_link() {
    let whole = "https://a.com/1234https://b.com";
    let mut em = screen(18, 3, whole.as_bytes());
    assert_eq!(one(&mut em, 0), (point(0, 0), point(0, 31), whole.into()));
    // The same where a line too long to store whole is cut: 256 rows of it are
    // one line, and the next starts with the scheme.
    let before = 255 * 18;
    let bytes = format!("{} {whole} {}", "x".repeat(before - 1), "x".repeat(40));
    let mut em = screen(18, 2, bytes.as_bytes());
    for row in [255, 256] {
        let found = on_cell(&mut em, row, 0, 0).expect("a link");
        let ends = (point(0, before as u32), point(1, 13));
        assert_eq!((found.start, found.end), ends, "from row {row}");
        assert_eq!(found.link.target, whole, "from row {row}");
    }
}

/// A screen 10 wide whose history ends with the first row of `line`, which
/// takes two: a taller screen took the second back as a line of its own.
fn torn(line: &str) -> VtEmulator {
    let mut em = screen(10, 2, format!("x\r\n{line}\r\ny\r\nz").as_bytes());
    em.resize(10, 3);
    assert_eq!(em.view().live(), LineNo(2), "the first row stayed");
    em
}

/// The first three rows of `em`, drawn.
fn from_top(em: &mut VtEmulator) -> Drawn {
    let cols = em.view().cols() as u16;
    let top = RowId {
        line: LineNo(0),
        sub: 0,
    };
    let offset_px = 0.0;
    drawn(em, cols, 3, Viewport::At { top, offset_px }, METRICS)
}

/// The address on cell `col` of row `row` of `drawn` and whether it is whole,
/// read of `em` at `revision`: for a click there as for the pointer over it.
fn read_on(
    em: &mut VtEmulator,
    drawn: &Drawn,
    (row, col): (usize, usize),
    revision: u64,
) -> Result<Option<(String, bool)>, Untold> {
    let at = CssPoint {
        x: col as f64 * 4.0 + 1.0,
        y: row as f64 * 5.0 + 1.0,
    };
    let place = Place::of(drawn, at).expect("a row");
    let now = Moment {
        revision,
        ..moment(drawn)
    };
    let mut told = |mut read: LinkRead| {
        let told = read.step(em, now);
        told.map(|told| told.map(|told| (told.found.link.target, told.whole)))
    };
    let over = told(LinkRead::over(drawn, &place, named));
    assert_eq!(told(LinkRead::near(drawn, &place, named)), over, "a click");
    over
}

#[test]
fn no_part_of_an_address_is_told_once_the_screen_s_wrap_in_it_is_gone() {
    // The second one's end starts with no character of a link's token.
    for (head, tail) in [("/aa/bb/ccc", "/dd.ts"), ("http://a.b", "$/c.ts")] {
        let whole = format!("{head}{tail}");
        // The second row written anew: as it was, or otherwise.
        for anew in [tail, "e.ts"] {
            let what = format!("{whole}, then {anew}");
            let mut em = torn(&whole);
            let drawn = from_top(&mut em);
            for row in [1, 2] {
                let told = read_on(&mut em, &drawn, (row, 3), 0);
                assert_eq!(told, Ok(Some((whole.clone(), true))), "{what}: row {row}");
            }
            feed(&mut em, format!("\x1b[1;1H\x1b[2K{anew}").as_bytes());
            for row in [1, 2] {
                let told = read_on(&mut em, &drawn, (row, 3), 1);
                assert_eq!(told, Err(Untold::Changed), "{what}: row {row}");
            }
            // Drawn anew, it is all there is.
            let drawn = from_top(&mut em);
            let told = read_on(&mut em, &drawn, (1, 3), 0);
            assert_eq!(told, Ok(Some((head.to_string(), true))), "{what}");
        }
    }
}

#[test]
fn an_address_the_screen_did_not_wrap_is_told_whatever_the_line_beside_it_became() {
    let told = |target: &str| Ok(Some((target.to_string(), true)));
    // The wrap is in the text after it, or before it.
    let cases = [
        ("/a/b.ts word", (1, 3), "e.ts", "/a/b.ts"),
        ("aaaaaaaaaa b /c.ts", (2, 4), " b /c.ts", "/c.ts"),
    ];
    for (line, on, anew, target) in cases {
        let mut em = torn(line);
        let drawn = from_top(&mut em);
        feed(&mut em, format!("\x1b[1;1H\x1b[2K{anew}").as_bytes());
        assert_eq!(read_on(&mut em, &drawn, on, 1), told(target), "{line}");
    }
    // The next line is another.
    let mut em = screen(20, 3, b"/aa/bb/ccc\r\nnext");
    let drawn = from_top(&mut em);
    feed(&mut em, b"\x1b[2;1H\x1b[2Ke.ts");
    assert_eq!(read_on(&mut em, &drawn, (0, 3), 1), told("/aa/bb/ccc"));
}

/// Whether line `line` of `em` is told full.
fn filled(em: &mut VtEmulator, line: u64) -> bool {
    let mut filled = None;
    em.scan(LineNo(line), Toward::Newer, |_, text| {
        filled = Some(text.filled());
        ControlFlow::Break(())
    });
    filled.expect("a held line")
}

#[test]
fn a_part_of_a_long_line_goes_on_in_the_next_though_no_row_of_it_was_the_last() {
    // Printed at 36 columns, the line takes more than 256 rows at 18: the
    // first of its parts ends in a row laid out anew.
    let whole = "https://a.com/1234https://b.com";
    let before = 255 * 18;
    let line = format!("{} {whole} {}", "x".repeat(before - 1), "x".repeat(40));
    let mut em = screen(36, 2, format!("{line}\r\nend").as_bytes());
    em.resize(18, 2);
    assert!(!filled(&mut em, 0));
    for row in [255, 256] {
        let found = on_cell(&mut em, row, 0, 0).expect("a link");
        let ends = (point(0, before as u32), point(1, 13));
        assert_eq!((found.start, found.end), ends, "from row {row}");
        assert_eq!(found.link.target, whole, "from row {row}");
    }
}

#[test]
fn a_head_goes_on_in_its_tail_on_the_screen_until_that_is_written_over() {
    // The path takes two rows; a taller screen takes the last of them.
    let mut em = screen(10, 2, b"/aa/bb/ccc/dd.ts\r\ny\r\nz");
    em.resize(10, 3);
    assert!(!filled(&mut em, 0));
    let target = |em: &mut VtEmulator, row| {
        let found = on_cell(em, row, 0, 0);
        found.map(|found| found.link.target)
    };
    for row in 0..=1 {
        let whole = Some("/aa/bb/ccc/dd.ts".to_string());
        assert_eq!(target(&mut em, row), whole, "from row {row}");
    }

    let drawn = drawn(&mut em, 10, 4, Viewport::Bottom, METRICS);
    let place = Place::of(&drawn, CORNER).expect("the head");
    feed(&mut em, b"\x1b[1;1H\x1b[2Ke.ts");
    let now = Moment {
        revision: drawn.source.revision + 1,
        ..moment(&drawn)
    };
    for mut read in [
        LinkRead::over(&drawn, &place, named),
        LinkRead::near(&drawn, &place, named),
    ] {
        let told = read.step(&mut em, now);
        assert_eq!(told, Err(Untold::Changed), "the tail drawn is gone");
    }
    // Drawn anew, what was cut off is not taken from the next line.
    assert_eq!(target(&mut em, 0), Some("/aa/bb/ccc".into()));
}

#[test]
fn a_path_cut_by_a_narrower_screen_goes_on_into_none() {
    let mut em = screen(10, 3, b"/aa/bb/ccc\r\na.ts\x1b[1;1H");
    assert_eq!(one(&mut em, 0).2, "/aa/bb/ccca.ts");
    // The cursor's line is cut, never laid out anew.
    for cols in [5, 10] {
        em.resize(cols, 3);
        let left = (point(0, 0), point(0, 5), "/aa/b".into());
        assert_eq!(one(&mut em, 0), left, "at {cols}");
        assert_eq!(in_line(&mut em, 1), [], "at {cols}");
    }
}

#[test]
fn a_link_across_lines_holds_every_cell_between_its_ends() {
    // A path wrapped by a program 10 wide, from cell 4 of line 1 to cell 2 of
    // line 3.
    let mut em = screen(10, 5, b"first\r\nsee /aa/bb\r\ncc/dd/ee/f\r\ngg");
    let ends = one(&mut em, 2);
    assert_eq!((ends.0, ends.1), (point(1, 4), point(3, 2)));
    let mut target = |line, col, pad| on_cell(&mut em, line, col, pad).is_some();
    assert!(target(1, 4, 0));
    assert!(!target(1, 3, 0));
    assert!(target(1, 3, PAD));
    assert!(target(2, 0, 0), "a line between");
    assert!(target(3, 1, 0));
    assert!(!target(3, 2, 0));
    assert!(target(3, 2, PAD));
    assert!(!target(0, 9, PAD));
}

// ---- how long a link may be ----

/// The address a click on the first cell of `em`'s text opens.
fn opened(em: &mut VtEmulator) -> Option<String> {
    on_cell(em, 0, 0, PAD).map(|found| found.link.target)
}

#[test]
fn an_address_a_program_wrapped_into_more_than_64_lines_is_whole() {
    let whole = format!("{:x<650}", "https://a.com/");
    let lines: Vec<&[u8]> = whole.as_bytes().chunks(10).collect();
    assert_eq!(lines.len(), 65);
    let mut em = screen(10, 2, &lines.join(&b"\r\n"[..]));
    let found = on_cell(&mut em, 0, 0, PAD).expect("a link");
    assert_eq!((found.start, found.end), (point(0, 0), point(64, 10)));
    assert_eq!(found.link.target, whole);
}

/// In one line, and wrapped by the program in the middle: each half is short
/// enough alone. One more character of the same kind takes no more of
/// [`MAPPED`], so it is the text that is too long.
#[test]
fn an_address_in_the_text_is_of_no_more_bytes_than_the_longest_or_none() {
    for (len, opens) in [(LONGEST, true), (LONGEST + 1, false)] {
        let whole = sized("https://a.com/", len);
        let (head, tail) = whole.split_at(LONGEST / 2);
        for (what, text) in [
            ("one line", whole.clone()),
            ("two lines", format!("{head}\r\n{tail}")),
        ] {
            let mut em = screen(1024, 2, text.as_bytes());
            let expected = opens.then_some(whole.as_str());
            assert!(opened(&mut em).as_deref() == expected, "{len} in {what}");
        }
    }
}

/// Far fewer bytes than [`LONGEST`], but of characters of one byte and of two
/// by turns: where each one's cell is takes a step of its own.
#[test]
fn an_address_whose_cells_take_more_than_is_kept_of_them_opens_nothing() {
    let start = "https://a.com/";
    let text = |steps: usize| -> String {
        let turns = ['é', 'x'].into_iter().cycle();
        start.chars().chain(turns.take(steps - 1)).collect()
    };
    let mut step = 0;
    screen(20, 2, start.as_bytes()).scan(LineNo(0), Toward::Newer, |_, line| {
        let part = Part::of(line, Edges::of(line), At::Start, Extent::Link);
        step = part.ok().flatten().expect("a part").mapped();
        ControlFlow::Break(())
    });
    let most = MAPPED / step;
    for (steps, opens) in [(most, true), (most + 1, false)] {
        let whole = text(steps);
        let mut em = screen(1024, 2, whole.as_bytes());
        let expected = opens.then_some(whole.as_str());
        assert!(opened(&mut em).as_deref() == expected, "{steps} steps");
    }

    // The steps of two lines would fit, but not with what is kept of a line
    // beside them.
    let (head, tail) = (text(most - 2), "xé");
    let cols = head.chars().count();
    let whole = format!("{head}{tail}");
    let mut em = screen(cols, 2, whole.as_bytes());
    assert!(opened(&mut em) == Some(whole), "one line");
    let mut em = screen(cols, 2, format!("{head}\r\n{tail}").as_bytes());
    assert_eq!(opened(&mut em), None, "two lines");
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
    // A click a cell before it opens it too.
    let near = on_cell(&mut em, 0, 5, PAD).map(|found| found.link.target);
    assert_eq!(near.as_deref(), Some("job-12"));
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
fn a_name_is_told_by_its_whole_word_past_what_ends_a_link() {
    let url = |target: &str| (LinkKind::Url, target.to_string());
    let mut em = screen(60, 2, b"[job-5](https://a.b/c) https://a.b/?to=[job-6]");
    let expected = [url("https://a.b/c"), url("https://a.b/?to=")];
    assert_eq!(led(&mut em, 0), expected);

    // The rest of its word is on the rows below. One of them written anew,
    // the word is not what was seen.
    let mut em = screen(10, 3, b"[job-5](https://a.b/c)");
    let drawn = from_top(&mut em);
    assert_eq!(read_on(&mut em, &drawn, (0, 2), 0), Ok(None));
    feed(&mut em, b"\x1b[2;1H\x1b[2K");
    let told = read_on(&mut em, &drawn, (0, 2), 1);
    assert_eq!(told, Err(Untold::Changed));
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
    // A line too long to store whole is cut after 256 rows of it, in the
    // first name; the program wrapped its end, in the second.
    let before = "x".repeat(2549);
    let bytes = format!("{before} see job-1234 now and one job-5\r\n6 files");
    let mut em = screen(10, 2, bytes.as_bytes());
    for (row, col) in [(255, 4), (256, 0)] {
        let found = on_cell(&mut em, row, col, 0).expect("a link");
        let ends = (point(0, 2554), point(1, 2));
        assert_eq!((found.start, found.end), ends, "from row {row}");
        assert_eq!(found.link.target, "job-1234", "from row {row}");
    }
    let last = on_cell(&mut em, 257, 5, 0);
    assert_eq!(last, None, "none at the program's wrap");
}
