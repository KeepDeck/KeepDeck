//! The diff-run's files and tests: the committed streams against both
//! references' snapshots, the classifier on hand-built pairs, and the
//! campaign over a directory of generated streams (`#[ignore]`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use super::classify::{classify, Frame, Rules};
use super::reader::{Printed, Reader};
use super::{
    run, xterm_color, xterm_underline_color, Class, CursorShown, Improvement, Item, Line, Marks,
    ModesShown, Outcome, Reference, Shot, Shown, Step, Stream, Style,
};
use crate::{props, width, LineNo, Palette, RowId};

#[path = "../../tests/conformance/hex.rs"]
mod hex;
use hex::unhex;

const REFERENCES: [&str; 2] = ["today", "unicode11"];

fn conformance() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/conformance")
}

fn number(value: &Value) -> usize {
    value.as_u64().expect("a number") as usize
}

/// The pane's theme, from the replies table's header.
fn palette() -> Palette {
    let text = std::fs::read_to_string(conformance().join("replies.json")).expect("replies.json");
    let header: Value = serde_json::from_str(&text).expect("json");
    let rgb = |value: &Value| {
        let bytes = unhex(value.as_str().expect("a colour"));
        [bytes[0], bytes[1], bytes[2]]
    };
    let header = &header["header"];
    let ansi: Vec<[u8; 3]> = header["ansi"]
        .as_array()
        .expect("sixteen")
        .iter()
        .map(rgb)
        .collect();
    Palette {
        foreground: rgb(&header["foreground"]),
        background: rgb(&header["background"]),
        cursor: rgb(&header["cursor"]),
        ansi: ansi.try_into().expect("sixteen colours"),
    }
}

fn read_stream(path: &Path) -> Stream {
    let text = std::fs::read_to_string(path).expect("a stream");
    let mut lines = text.lines().filter(|line| !line.trim().is_empty());
    let header: Value = serde_json::from_str(lines.next().expect("a header")).expect("json");
    let steps = lines
        .map(|line| {
            let step: Value = serde_json::from_str(line).expect("json");
            if let Some(bytes) = step["bytes"].as_str() {
                Step::Bytes(unhex(bytes))
            } else if let Some(size) = step["resize"].as_array() {
                Step::Resize(number(&size[0]), number(&size[1]))
            } else {
                assert_eq!(step["quiet"], json!(true), "a step: {line}");
                Step::Quiet
            }
        })
        .collect();
    Stream {
        cols: number(&header["cols"]),
        rows: number(&header["rows"]),
        scrollback: number(&header["scrollback"]),
        steps,
    }
}

fn read_style(value: &Value) -> Style {
    let field = |at: usize| value[at].as_i64().expect("a number");
    let underline = field(5) as u8;
    let link = value[7].as_str().expect("a link");
    Style {
        fg: xterm_color(field(0), field(1)),
        bg: xterm_color(field(2), field(3)),
        flags: field(4) as u8,
        underline,
        underline_color: (underline != 0)
            .then(|| xterm_underline_color(field(6)))
            .flatten(),
        link: (!link.is_empty()).then(|| link.to_string()),
    }
}

/// A snapshot line at `cols`: one code point a cell from its text, its
/// exceptions, its style runs.
fn read_line(value: &Value, cols: usize, styles: &[Style]) -> Line {
    let text: Vec<char> = value[1].as_str().expect("text").chars().collect();
    let mut cells: Vec<(Vec<char>, u8)> = (0..cols)
        .map(|col| match text.get(col) {
            Some(&c) => (vec![c], 1),
            None => (Vec::new(), 1),
        })
        .collect();
    for exception in value[2].as_array().expect("exceptions") {
        let col = number(&exception[0]);
        let chars = exception[1]
            .as_array()
            .expect("code points")
            .iter()
            .map(|point| {
                char::from_u32(number(point) as u32).unwrap_or(char::REPLACEMENT_CHARACTER)
            })
            .collect();
        cells[col] = (chars, number(&exception[2]) as u8);
    }
    let runs: Vec<(usize, usize)> = value[3]
        .as_array()
        .expect("runs")
        .iter()
        .map(|run| (number(&run[0]), number(&run[1])))
        .collect();
    let cells = cells
        .into_iter()
        .enumerate()
        .map(|(col, (chars, width))| {
            let run = runs
                .iter()
                .rev()
                .find(|run| run.0 <= col)
                .map_or(0, |run| run.1);
            Shown::new(chars, width, styles[run].clone())
        })
        .collect();
    Line {
        wrapped: value[0] == json!(1),
        cells,
    }
}

/// A reference's snapshots of `stream`, its lines read at the width each
/// point had.
fn read_reference(path: &Path, stream: &Stream) -> Reference {
    let text = std::fs::read_to_string(path).unwrap_or_else(|_| {
        panic!(
            "{}: no snapshot; xterm.js 5.5 made them through a generator since removed, \
             kept in git history (the README's Conformance)",
            path.display()
        )
    });
    let snapshot: Value = serde_json::from_str(&text).expect("json");
    let styles: Vec<Style> = snapshot["styles"]
        .as_array()
        .expect("styles")
        .iter()
        .map(read_style)
        .collect();
    let lines = snapshot["lines"].as_array().expect("lines");
    let mut cols_at = Vec::with_capacity(stream.steps.len());
    let mut cols = stream.cols.max(2);
    for step in &stream.steps {
        if let Step::Resize(width, _) = step {
            cols = (*width).max(2);
        }
        cols_at.push(cols);
    }
    let points = snapshot["points"]
        .as_array()
        .expect("points")
        .iter()
        .map(|point| {
            let step = number(&point["step"]);
            let cursor = point["cursor"].as_array().expect("a cursor");
            let modes = point["modes"].as_array().expect("modes");
            let shot = Shot {
                alt: point["buffer"] == json!("alt"),
                history: number(&point["history"]),
                lines: point["held"]
                    .as_array()
                    .expect("held")
                    .iter()
                    .map(|index| read_line(&lines[number(index)], cols_at[step], &styles))
                    .collect(),
                cursor: CursorShown {
                    x: number(&cursor[0]),
                    y: number(&cursor[1]),
                    hidden: cursor[2] == json!(1),
                },
                modes: ModesShown {
                    cursor_keys: modes[0] == json!(1),
                    bracketed_paste: modes[1] == json!(1),
                    tracking: modes[2].as_str().expect("tracking").to_string(),
                    focus: modes[3] == json!(1),
                    encoding: modes[4].as_str().expect("encoding").to_string(),
                },
                replies: unhex(point["replies"].as_str().expect("replies")),
            };
            (step, shot)
        })
        .collect();
    Reference {
        widths: snapshot["widths"]
            .as_array()
            .expect("widths")
            .iter()
            .filter_map(|pair| {
                let point = char::from_u32(number(&pair[0]) as u32)?;
                Some((point, number(&pair[1]) as u8))
            })
            .collect(),
        error: snapshot["referenceError"].as_object().map(|error| {
            (
                number(&error["step"]),
                error["message"].as_str().expect("a message").to_string(),
            )
        }),
        points,
    }
}

/// The streams in `dir`, by name.
fn streams(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .expect("the streams")
        .filter_map(|entry| {
            let name = entry.ok()?.file_name().into_string().ok()?;
            name.strip_suffix(".jsonl").map(str::to_string)
        })
        .collect();
    names.sort();
    names
}

/// Every stream in `streams` against both references' snapshots in
/// `snapshots`: the outcomes by reference and stream.
fn run_all(streams_dir: &Path, snapshots: &Path) -> BTreeMap<&'static str, Vec<(String, Outcome)>> {
    let palette = palette();
    let mut all = BTreeMap::new();
    for name in streams(streams_dir) {
        let stream = read_stream(&streams_dir.join(format!("{name}.jsonl")));
        for reference in REFERENCES {
            let path = snapshots.join(format!("{name}.{reference}.json"));
            let outcome = run(&stream, &read_reference(&path, &stream), palette);
            all.entry(reference)
                .or_insert_with(Vec::new)
                .push((name.clone(), outcome));
        }
    }
    all
}

/// Per reference: the class counts (`lnm` has no predicate and stays 0),
/// the compared and skipped points, the reference errors and every
/// unclassified divergence.
fn report(all: &BTreeMap<&'static str, Vec<(String, Outcome)>>) -> Value {
    let mut report = serde_json::Map::new();
    for (reference, outcomes) in all {
        let mut classes: BTreeMap<&str, usize> = BTreeMap::from([("lnm", 0)]);
        let (mut compared, mut skipped) = (0, 0);
        let mut errors = Vec::new();
        let mut unclassified = Vec::new();
        for (name, outcome) in outcomes {
            compared += outcome.compared;
            skipped += outcome.skipped;
            if let Some((step, message)) = &outcome.reference_error {
                errors.push(json!({ "stream": name, "step": step, "message": message }));
            }
            for divergence in &outcome.divergences {
                *classes.entry(divergence.class.name()).or_default() += 1;
                if divergence.class == Class::Unclassified {
                    unclassified.push(json!({
                        "stream": name,
                        "step": divergence.step,
                        "item": format!("{:?}", divergence.item),
                        "detail": divergence.detail,
                    }));
                }
            }
            if outcome.compared == 0 {
                unclassified.push(json!({ "stream": name, "detail": "no point was compared" }));
            }
        }
        report.insert(
            reference.to_string(),
            json!({
                "streams": outcomes.len(),
                "compared": compared,
                "skipped": skipped,
                "classes": classes,
                "referenceErrors": errors,
                "unclassified": unclassified,
            }),
        );
    }
    Value::Object(report)
}

fn unclassified(report: &Value) -> Vec<String> {
    REFERENCES
        .iter()
        .flat_map(|reference| {
            report[reference]["unclassified"]
                .as_array()
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .map(move |divergence| format!("{reference}: {divergence}"))
        })
        .collect()
}

#[test]
fn committed_streams_match_xterm_or_fall_in_a_class() {
    let dir = conformance();
    let all = run_all(&dir.join("streams"), &dir.join("snapshots"));
    let report = report(&all);
    for reference in REFERENCES {
        eprintln!("{reference}: {}", report[reference]);
    }
    assert!(
        report["today"]["streams"].as_u64() > Some(60),
        "the streams were read"
    );
    // A reference error ends a stream's comparison: only the stream made
    // for it may throw in xterm, where it is made to.
    for reference in REFERENCES {
        let errors: Vec<(&str, u64)> = report[reference]["referenceErrors"]
            .as_array()
            .expect("the errors")
            .iter()
            .map(|error| {
                let stream = error["stream"].as_str().expect("a stream");
                (stream, error["step"].as_u64().expect("a step"))
            })
            .collect();
        assert_eq!(errors, [("ed1-last-row-no-history", 2)], "{reference}");
    }
    let unclassified = unclassified(&report);
    assert!(
        unclassified.is_empty(),
        "{} unclassified:\n{}",
        unclassified.len(),
        unclassified.join("\n")
    );
}

/// The campaign: every stream in `VT_CAMPAIGN_DIR` against the snapshots
/// beside it, written through xterm.js by the snapshots' generator on a
/// commit that still has it (the README's campaigns). Writes `report.json`
/// there.
#[test]
#[ignore = "the campaign: VT_CAMPAIGN_DIR holds the streams and their snapshots"]
fn campaign() {
    let dir = PathBuf::from(std::env::var("VT_CAMPAIGN_DIR").expect("VT_CAMPAIGN_DIR"));
    let all = run_all(&dir, &dir);
    let report = report(&all);
    let text = serde_json::to_string_pretty(&report).expect("json");
    std::fs::write(dir.join("report.json"), text).expect("report.json");
    for reference in REFERENCES {
        eprintln!(
            "{reference}: {} streams, {} compared, {} skipped, classes {}, {} reference errors",
            report[reference]["streams"],
            report[reference]["compared"],
            report[reference]["skipped"],
            report[reference]["classes"],
            report[reference]["referenceErrors"]
                .as_array()
                .map_or(0, Vec::len)
        );
    }
    let unclassified = unclassified(&report);
    assert!(
        unclassified.is_empty(),
        "{} unclassified (report.json):\n{}",
        unclassified.len(),
        unclassified
            .iter()
            .take(20)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
}

// --- The classifier on hand-built pairs ------------------------------------

/// A cell: its text and width (`""` with width 0 is a spacer).
fn cell(text: &str, width: u8) -> Shown {
    Shown::new(text.chars().collect(), width, Style::default())
}

fn row(wrapped: bool, cells: Vec<Shown>) -> Line {
    Line { wrapped, cells }
}

/// Narrow cells, one a char.
fn narrow(text: &str) -> Vec<Shown> {
    text.chars().map(|c| cell(&c.to_string(), 1)).collect()
}

/// A shown cursor at `x`, `y`.
fn at(x: usize, y: usize) -> CursorShown {
    CursorShown {
        x,
        y,
        hidden: false,
    }
}

fn shot(alt: bool, lines: Vec<Line>, rows: usize) -> Shot {
    Shot {
        alt,
        history: lines.len() - rows,
        lines,
        cursor: at(0, 0),
        modes: ModesShown {
            cursor_keys: false,
            bracketed_paste: false,
            tracking: "none".to_string(),
            focus: false,
            encoding: "DEFAULT".to_string(),
        },
        replies: Vec::new(),
    }
}

/// xterm measuring every code point of `text` as Ink does alone, but for
/// `apart`.
fn widths(text: &str, apart: &[(char, u8)]) -> BTreeMap<char, u8> {
    let mut widths: BTreeMap<char, u8> = text
        .chars()
        .filter(|c| !c.is_ascii())
        .map(|c| (c, width::ink_width(&c.to_string()) as u8))
        .collect();
    widths.extend(apart.iter().copied());
    widths
}

/// Our row `n`, one row per line as the tests' shots are numbered.
fn id(n: u64) -> RowId {
    RowId {
        line: LineNo(n),
        sub: 0,
    }
}

/// The classes `classify` gives, by item.
fn classes(
    ours: &Shot,
    theirs: &Shot,
    widths: &BTreeMap<char, u8>,
    marks: &mut Marks,
) -> Vec<(Item, Class)> {
    let ids: Vec<RowId> = (0..ours.lines.len() as u64).map(id).collect();
    let frame = Frame {
        cols: ours.lines[0].cells.len(),
        scrollback: 10,
        ids: &ids,
        ours,
        theirs,
        widths,
    };
    classify(&frame, marks)
        .into_iter()
        .map(|(item, class, _)| (item, class))
        .collect()
}

#[test]
fn classifier_does_not_excuse_a_wrong_join() {
    // UAX #29 joins `e` and U+0301 and xterm's width of the mark is 0:
    // splitting them is a bug, whatever the widths say.
    let ours = shot(
        false,
        vec![row(
            false,
            vec![cell("e", 1), cell("\u{301}", 1), cell("b", 1), cell("", 1)],
        )],
        1,
    );
    let theirs = shot(
        false,
        vec![row(
            false,
            vec![cell("e\u{301}", 1), cell("b", 1), cell("", 1), cell("", 1)],
        )],
        1,
    );
    let widths = widths("\u{301}", &[]);
    assert_eq!(
        classes(&ours, &theirs, &widths, &mut Marks::default()),
        [(Item::Row(0), Class::Unclassified)]
    );
}

#[test]
fn classifier_does_not_excuse_a_blank_after_a_narrow_cluster() {
    // `漢` spans two columns: no padding follows it.
    let ours = shot(
        false,
        vec![row(
            false,
            vec![cell("漢", 2), cell("", 0), cell("", 1), cell("c", 1)],
        )],
        1,
    );
    let theirs = shot(
        false,
        vec![row(
            false,
            vec![cell("漢", 2), cell("", 0), cell("b", 1), cell("c", 1)],
        )],
        1,
    );
    let widths = widths("漢", &[]);
    assert_eq!(
        classes(&ours, &theirs, &widths, &mut Marks::default()),
        [(Item::Row(0), Class::Unclassified)]
    );
}

#[test]
fn classifier_excuses_a_uax29_join_xterm_splits() {
    for cluster in ["\u{915}\u{93f}", "\u{915}\u{94d}\u{937}"] {
        // Ours joins the spacing mark or the conjunct; xterm gives the last
        // code point a cell of its own.
        let chars: Vec<char> = cluster.chars().collect();
        let span = width::span(cluster, 5);
        let mut mine = vec![Shown::new(
            chars.clone(),
            span.min(2) as u8,
            Style::default(),
        )];
        mine.extend((1..span).map(|at| cell("", u8::from(at != 1))));
        mine.extend(narrow("xyz"));
        mine.resize(5, cell("", 1));
        let head: String = chars[..chars.len() - 1].iter().collect();
        let mut xterm = vec![cell(&head, 1), cell(&chars[chars.len() - 1].to_string(), 1)];
        xterm.extend(narrow("xyz"));
        xterm.resize(5, cell("", 1));
        let ours = shot(false, vec![row(false, mine)], 1);
        let theirs = shot(false, vec![row(false, xterm)], 1);
        let widths = widths(cluster, &[]);
        assert_eq!(
            classes(&ours, &theirs, &widths, &mut Marks::default()),
            [(Item::Row(0), Class::Widths)],
            "{cluster}"
        );
    }
}

#[test]
fn classifier_excuses_a_dropped_default_ignorable() {
    // xterm keeps U+200B (width 0) in the cell before; ours drops it alone.
    let ours = shot(false, vec![row(false, narrow("ab  "))], 1);
    let mut xterm = vec![cell("a\u{200b}", 1)];
    xterm.extend(narrow("b  "));
    let theirs = shot(false, vec![row(false, xterm)], 1);
    let widths = widths("\u{200b}", &[('\u{200b}', 0)]);
    assert_eq!(
        classes(&ours, &theirs, &widths, &mut Marks::default()),
        [(Item::Row(0), Class::Widths)]
    );
}

#[test]
fn classifier_does_not_excuse_a_lost_zero_width_mark() {
    // U+FFF9 is a format character UAX #29 does not join, zero-width to
    // both xterm and Ink and not default-ignorable: xterm keeps it in the
    // cell before; ours has it nowhere — lost.
    let mark = '\u{fff9}';
    assert_eq!(width::ink_width(&mark.to_string()), 0);
    assert!(!width::joins(&mut String::new(), ['a'], mark) && !width::is_default_ignorable(mark));
    let ours = shot(false, vec![row(false, narrow("ab  "))], 1);
    let mut xterm = vec![cell(&format!("a{mark}"), 1)];
    xterm.extend(narrow("b  "));
    let theirs = shot(false, vec![row(false, xterm)], 1);
    let widths = widths(&mark.to_string(), &[]);
    assert_eq!(
        classes(&ours, &theirs, &widths, &mut Marks::default()),
        [(Item::Row(0), Class::Unclassified)]
    );
}

#[test]
fn classifier_excuses_padding() {
    // `कोः` spans three columns as Ink counts it: the third is padding,
    // where xterm (as wide as two here) has the next character.
    let cluster = "\u{915}\u{94b}\u{903}";
    assert_eq!(width::ink_width(cluster), 3);
    let ours = shot(
        false,
        vec![row(
            false,
            vec![cell(cluster, 2), cell("", 0), cell("", 1), cell("x", 1)],
        )],
        1,
    );
    let theirs = shot(
        false,
        vec![row(
            false,
            vec![cell(cluster, 2), cell("", 0), cell("x", 1), cell("", 1)],
        )],
        1,
    );
    let widths = widths(cluster, &[]);
    assert_eq!(
        classes(&ours, &theirs, &widths, &mut Marks::default()),
        [(Item::Row(0), Class::Widths)]
    );
}

#[test]
fn classifier_excuses_a_wider_emoji_and_its_row() {
    // Unicode 6 gives 👍 one column, Ink two: the row from there on, and
    // the row that continues it, are `widths`.
    let mut first = vec![cell("👍", 2), cell("", 0)];
    first.extend(narrow("ab"));
    let ours = shot(false, vec![row(false, first), row(true, narrow("c   "))], 2);
    let mut first = vec![cell("👍", 1)];
    first.extend(narrow("abc"));
    let theirs = shot(false, vec![row(false, first), row(true, narrow("    "))], 2);
    let widths = widths("👍", &[('👍', 1)]);
    assert_eq!(
        classes(&ours, &theirs, &widths, &mut Marks::default()),
        [(Item::Row(1), Class::Widths), (Item::Row(0), Class::Widths)]
    );
}

/// `aaa👍` and `zz` on four columns: ours wraps the emoji (two columns),
/// xterm's fits (one).
fn shifted(theirs_last: &str) -> (Shot, Shot, BTreeMap<char, u8>) {
    let mut wrapped = vec![cell("👍", 2), cell("", 0)];
    wrapped.extend(narrow("  "));
    let ours = shot(
        false,
        vec![
            row(false, narrow("aaa ")),
            row(true, wrapped),
            row(false, narrow("zz  ")),
        ],
        3,
    );
    let mut first = narrow("aaa");
    first.push(cell("👍", 1));
    let theirs = shot(
        false,
        vec![
            row(false, first),
            row(false, narrow(theirs_last)),
            row(false, narrow("    ")),
        ],
        3,
    );
    (ours, theirs, widths("👍", &[('👍', 1)]))
}

#[test]
fn displacement_matches_lines_shifted_by_a_wider_emoji() {
    let (ours, theirs, widths) = shifted("zz  ");
    assert_eq!(
        classes(&ours, &theirs, &widths, &mut Marks::default()),
        [
            (Item::Row(2), Class::Widths),
            (Item::Row(1), Class::Widths),
            (Item::Row(0), Class::Displaced)
        ]
    );
}

#[test]
fn displacement_fails_on_changed_content() {
    let (ours, theirs, widths) = shifted("zy  ");
    assert_eq!(
        classes(&ours, &theirs, &widths, &mut Marks::default()),
        [
            (Item::Row(2), Class::Widths),
            (Item::Row(1), Class::Widths),
            (Item::Row(0), Class::Unclassified)
        ]
    );
}

#[test]
fn reflow_class_is_alt_only() {
    // Past the narrowest width the alternate buffer had, a blank of ours
    // where xterm shows a cell is reflow; back on the main buffer, which
    // reflows on both sides, it has no class.
    for alt in [true, false] {
        let leave = if alt { "" } else { "\x1b[?1049l" };
        let stream = Stream {
            cols: 4,
            rows: 1,
            scrollback: 10,
            steps: vec![
                Step::Bytes(b"\x1b[?1049h".to_vec()),
                Step::Resize(2, 1),
                Step::Resize(4, 1),
                Step::Bytes(format!("{leave}ab").into_bytes()),
                Step::Quiet,
            ],
        };
        let reference = Reference {
            widths: BTreeMap::new(),
            error: None,
            points: vec![(4, shot(alt, vec![row(false, narrow("abcd"))], 1))],
        };
        let rows: Vec<Class> = run(&stream, &reference, palette())
            .divergences
            .into_iter()
            .filter(|divergence| divergence.item == Item::Row(0))
            .map(|divergence| divergence.class)
            .collect();
        let expected = if alt {
            Class::Reflow
        } else {
            Class::Unclassified
        };
        assert_eq!(rows, [expected], "alt {alt}");
    }
}

#[test]
fn wide_pair_hygiene_needs_the_rest_of_the_row_to_match() {
    // DECAWM off: a narrow `z` over `漢`'s tail. xterm keeps the head; ours
    // blanks it.
    let ours = shot(false, vec![row(false, narrow("a z"))], 1);
    let theirs = shot(
        false,
        vec![row(false, vec![cell("a", 1), cell("漢", 2), cell("z", 1)])],
        1,
    );
    let widths = widths("漢", &[]);
    assert_eq!(
        classes(&ours, &theirs, &widths, &mut Marks::default()),
        [(
            Item::Row(0),
            Class::Improvement(Improvement::WidePairHygiene)
        )]
    );
    let other = shot(
        false,
        vec![row(false, vec![cell("b", 1), cell("漢", 2), cell("z", 1)])],
        1,
    );
    assert_eq!(
        classes(&ours, &other, &widths, &mut Marks::default()),
        [(Item::Row(0), Class::Unclassified)]
    );
}

#[test]
fn classifier_excuses_a_split_mark_whose_base_was_written_over() {
    // xterm gave the halfwidth sound mark a cell of its own after `カ`;
    // ours joined it. `カ` is gone, written over: xterm's lone mark is the
    // evidence (rule 3 on one side).
    let ours = shot(false, vec![row(false, narrow("abEE"))], 1);
    let theirs = shot(
        false,
        vec![row(
            false,
            vec![
                cell("a", 1),
                cell("b", 1),
                cell("\u{ff9e}", 1),
                cell("E", 1),
            ],
        )],
        1,
    );
    let widths = widths("\u{ff9e}", &[]);
    assert_eq!(
        classes(&ours, &theirs, &widths, &mut Marks::default()),
        [(Item::Row(0), Class::Widths)]
    );
}

#[test]
fn displacement_matches_a_line_a_wider_character_moved_along() {
    // A cursor a width moved writes the same text a column further.
    let ours = shot(false, vec![row(false, narrow("  kC"))], 1);
    let theirs = shot(false, vec![row(false, narrow(" kC "))], 1);
    let mut marks = Marks {
        displaced: true,
        ..Marks::default()
    };
    assert_eq!(
        classes(&ours, &theirs, &BTreeMap::new(), &mut marks),
        [(Item::Row(0), Class::Displaced)]
    );
    let other = shot(false, vec![row(false, narrow(" kD "))], 1);
    assert_eq!(
        classes(&ours, &other, &BTreeMap::new(), &mut marks),
        [(Item::Row(0), Class::Unclassified)]
    );
}

#[test]
fn a_cluster_xterm_splits_is_widths_wherever_it_stands() {
    // Ours wrote the flag a column further and as wide as Ink counts
    // `🇺🇦` + VS16 (one column); xterm gave each regional indicator one.
    // The cells never pair up, but xterm's two make one UAX #29 cluster.
    let flag = "\u{1f1fa}\u{1f1e6}\u{fe0f}";
    let ours = shot(
        false,
        vec![row(
            false,
            vec![cell("", 1), cell("", 1), cell(flag, 1), cell("%", 1)],
        )],
        1,
    );
    let theirs = shot(
        false,
        vec![row(
            false,
            vec![
                cell("", 1),
                cell("\u{1f1fa}", 1),
                cell("\u{1f1e6}\u{fe0f}", 1),
                cell("%", 1),
            ],
        )],
        1,
    );
    let widths = widths(flag, &[]);
    let mut marks = Marks {
        displaced: true,
        ..Marks::default()
    };
    assert_eq!(
        classes(&ours, &theirs, &widths, &mut marks),
        [(Item::Row(0), Class::Widths)]
    );
}

#[test]
fn sgr59_improvement_needs_only_the_underline_colour_to_differ() {
    let underlined = |colour: Option<crate::TermColor>, text: &str| {
        let style = Style {
            underline: 1,
            underline_color: colour,
            ..Style::default()
        };
        Shown::new(text.chars().collect(), 1, style)
    };
    let white = Some(crate::TermColor::Rgb {
        r: 255,
        g: 255,
        b: 255,
    });
    let ours = shot(false, vec![row(false, vec![underlined(None, "f")])], 1);
    let theirs = shot(false, vec![row(false, vec![underlined(white, "f")])], 1);
    let printed = || Marks {
        sgr59: [(false, id(0))].into(),
        ..Marks::default()
    };
    assert_eq!(
        classes(&ours, &theirs, &BTreeMap::new(), &mut printed()),
        [(
            Item::Row(0),
            Class::Improvement(Improvement::Sgr59DefaultUnderline)
        )]
    );
    // The line was not printed under SGR 59 (an explicit white lost), or
    // on the other buffer.
    for mut marks in [
        Marks::default(),
        Marks {
            sgr59: [(true, id(0))].into(),
            ..Marks::default()
        },
    ] {
        assert_eq!(
            classes(&ours, &theirs, &BTreeMap::new(), &mut marks),
            [(Item::Row(0), Class::Unclassified)]
        );
    }
    let red = Some(crate::TermColor::Rgb { r: 255, g: 0, b: 0 });
    for other in [underlined(white, "g"), underlined(red, "f")] {
        let other = shot(false, vec![row(false, vec![other])], 1);
        assert_eq!(
            classes(&ours, &other, &BTreeMap::new(), &mut printed()),
            [(Item::Row(0), Class::Unclassified)]
        );
    }
}

#[test]
fn sgr59_marks_what_is_printed_until_the_colour_is_set_again() {
    // xterm's pen reads SGR 59's colour back as white until SGR 0, SGR 58,
    // DECSTR or RIS; an RGB 58 carries 59 as a parameter of its own.
    let white = |theirs: &mut Shot| {
        let cell = &mut theirs.lines[0].cells[0];
        cell.style.underline_color = Some(crate::TermColor::Rgb {
            r: 255,
            g: 255,
            b: 255,
        });
    };
    let sgr59 = Class::Improvement(Improvement::Sgr59DefaultUnderline);
    for (written, expected) in [
        ("\x1b[4;59mf", sgr59),
        ("\x1b[4;59;24;4mf", sgr59),
        ("\x1b[4;59mf\x1b[mf", sgr59),
        ("\x1b[4;59;0;4mf", Class::Unclassified),
        ("\x1b[4;59;58;5;1mf", Class::Unclassified),
        ("\x1b[4;59m\x1b[!p\x1b[4mf", Class::Unclassified),
        ("\x1b[4;59m\x1bc\x1b[4mf", Class::Unclassified),
        ("\x1b[4;58;2;59;1;1mf", Class::Unclassified),
        ("\x1b[4mf", Class::Unclassified),
    ] {
        let stream = Stream {
            cols: 4,
            rows: 1,
            scrollback: 10,
            steps: vec![bytes(written), Step::Quiet],
        };
        let found = altered(&stream, BTreeMap::new(), |theirs| {
            white(theirs);
            theirs.lines[0].cells[0].style.underline = 1;
        });
        assert_eq!(found, [(Item::Row(0), expected)], "{written:?}");
    }
}

#[test]
fn displacement_takes_extra_lines_only_where_the_history_limit_took_them() {
    // Ours holds a line more at the top: displaced only if xterm's history
    // is at its limit (10 here), which dropped it.
    let ours = shot(
        false,
        vec![row(false, narrow("top")), row(false, narrow("ab "))],
        1,
    );
    for (history, expected) in [(10, Class::Displaced), (0, Class::Unclassified)] {
        let mut theirs = shot(false, vec![row(false, narrow("ab "))], 1);
        theirs.history = history;
        let mut marks = Marks {
            displaced: true,
            ..Marks::default()
        };
        let found = classes(&ours, &theirs, &BTreeMap::new(), &mut marks);
        assert!(!found.is_empty());
        assert!(
            found.iter().all(|(_, class)| *class == expected),
            "history {history}: {found:?}"
        );
    }
}

#[test]
fn a_width_written_over_still_opens_displacement() {
    // 👍 takes two columns here and one in Unicode 6; erased, it leaves
    // only the cursor moved, and what follows lands a column apart.
    let stream = Stream {
        cols: 4,
        rows: 1,
        scrollback: 10,
        steps: vec![Step::Bytes("👍\x1b[2Kx".as_bytes().to_vec()), Step::Quiet],
    };
    let mut theirs = shot(false, vec![row(false, narrow(" x  "))], 1);
    theirs.cursor = at(2, 0);
    for (written, expected) in [("👍", Class::Displaced), ("ab", Class::Unclassified)] {
        let stream = Stream {
            steps: vec![
                Step::Bytes(format!("{written}\x1b[2Kx").into_bytes()),
                Step::Quiet,
            ],
            ..stream.clone()
        };
        let reference = Reference {
            widths: widths("👍", &[('👍', 1)]),
            error: None,
            points: vec![(1, theirs.clone())],
        };
        let classes: Vec<(Item, Class)> = run(&stream, &reference, palette())
            .divergences
            .into_iter()
            .map(|divergence| (divergence.item, divergence.class))
            .collect();
        assert_eq!(
            classes,
            [(Item::Row(0), expected), (Item::Cursor, expected)],
            "{written}"
        );
    }
}

#[test]
fn cluster_cap_needs_ours_to_be_xterm_s_first_32() {
    let long: String = std::iter::once('e')
        .chain(std::iter::repeat_n('\u{301}', 40))
        .collect();
    let capped: String = long.chars().take(32).collect();
    let theirs = shot(
        false,
        vec![row(false, vec![cell(&long, 1), cell("x", 1)])],
        1,
    );
    let widths = widths("\u{301}", &[]);
    for (ours, expected) in [
        (capped.as_str(), Class::Improvement(Improvement::ClusterCap)),
        ("e\u{301}", Class::Unclassified),
    ] {
        let ours = shot(
            false,
            vec![row(false, vec![cell(ours, 1), cell("x", 1)])],
            1,
        );
        assert_eq!(
            classes(&ours, &theirs, &widths, &mut Marks::default()),
            [(Item::Row(0), expected)]
        );
    }
}

#[test]
fn ed1_class_needs_the_marked_line_and_equal_cells() {
    let ours = shot(
        false,
        vec![row(false, narrow("ab")), row(false, narrow("cd"))],
        2,
    );
    let theirs = shot(
        false,
        vec![row(false, narrow("ab")), row(true, narrow("cd"))],
        2,
    );
    let other = shot(
        false,
        vec![row(false, narrow("ab")), row(true, narrow("ce"))],
        2,
    );
    for (theirs, marked, expected) in [
        (
            &theirs,
            true,
            Class::Improvement(Improvement::Ed1WrapBelowCursor),
        ),
        (&theirs, false, Class::Unclassified),
        (&other, true, Class::Unclassified),
    ] {
        let mut marks = Marks::default();
        if marked {
            marks.ed1.insert(id(1));
        }
        assert_eq!(
            classes(&ours, theirs, &BTreeMap::new(), &mut marks),
            [(Item::Row(0), expected)]
        );
    }
}

#[test]
fn a_cursor_report_follows_a_widths_cursor() {
    // 👍 moved the cursor on a widths row: the CPR it answered is widths
    // too, and any other reply is not.
    let mut first = vec![cell("👍", 2), cell("", 0)];
    first.extend(narrow("ab"));
    let mut ours = shot(false, vec![row(false, first)], 1);
    let mut second = vec![cell("👍", 1)];
    second.extend(narrow("ab "));
    let mut theirs = shot(false, vec![row(false, second)], 1);
    (ours.cursor, theirs.cursor) = (at(4, 0), at(3, 0));
    let widths = widths("👍", &[('👍', 1)]);
    for (replies, expected) in [
        ((&b"\x1b[1;5R"[..], &b"\x1b[1;4R"[..]), Class::Widths),
        (
            (&b"\x1b[1;5R\x1b[0n"[..], &b"\x1b[1;4R"[..]),
            Class::Unclassified,
        ),
    ] {
        ours.replies = replies.0.to_vec();
        theirs.replies = replies.1.to_vec();
        let found = classes(&ours, &theirs, &widths, &mut Marks::default());
        assert_eq!(found.last(), Some(&(Item::Replies, expected)));
    }
}

#[test]
fn a_row_stays_widths_from_its_column_until_it_matches() {
    // 👍 makes the row widths from column 0; written over by `x` on both
    // sides, the row still differs where it moved, and stays widths until
    // the two match again.
    let mut first = vec![cell("👍", 2), cell("", 0)];
    first.extend(narrow("ab"));
    let mut second = vec![cell("👍", 1)];
    second.extend(narrow("ab "));
    let widths = widths("👍", &[('👍', 1)]);
    let point = |ours: Vec<Shown>, theirs: Vec<Shown>| {
        (
            shot(false, vec![row(false, ours)], 1),
            shot(false, vec![row(false, theirs)], 1),
        )
    };
    let written_over = point(narrow("x ab"), narrow("xab "));
    let mut marks = Marks::default();
    let (ours, theirs) = point(first, second);
    assert_eq!(
        classes(&ours, &theirs, &widths, &mut marks),
        [(Item::Row(0), Class::Widths)]
    );
    assert_eq!(
        classes(&written_over.0, &written_over.1, &widths, &mut marks),
        [(Item::Row(0), Class::Widths)]
    );
    let (ours, theirs) = point(narrow("same"), narrow("same"));
    assert_eq!(classes(&ours, &theirs, &widths, &mut marks), []);
    assert_eq!(
        classes(&written_over.0, &written_over.1, &widths, &mut marks),
        [(Item::Row(0), Class::Unclassified)]
    );
    assert_eq!(
        classes(
            &written_over.0,
            &written_over.1,
            &widths,
            &mut Marks::default()
        ),
        [(Item::Row(0), Class::Unclassified)]
    );
}

#[test]
fn a_moved_cursor_and_what_it_wrote_are_displaced_until_a_point_matches() {
    // A width moved the cursor: the cursor and the lines it wrote differ
    // with no widths cell left to show for it.
    let ours = shot(false, vec![row(false, narrow("xy  "))], 1);
    let mut theirs = shot(false, vec![row(false, narrow(" xy "))], 1);
    theirs.cursor = at(1, 0);
    let moved = || Marks {
        cursor_moved: true,
        written_moved: [((false, id(0)), 1)].into(),
        drift: 1,
        ..Marks::default()
    };
    let none = BTreeMap::new();
    assert_eq!(
        classes(&ours, &theirs, &none, &mut moved()),
        [
            (Item::Row(0), Class::Displaced),
            (Item::Cursor, Class::Displaced)
        ]
    );
    for (mut marks, expected) in [
        // Moved further than what was printed can move it.
        (
            Marks {
                written_moved: [((false, id(0)), 0)].into(),
                drift: 0,
                ..moved()
            },
            [
                (Item::Row(0), Class::Unclassified),
                (Item::Cursor, Class::Unclassified),
            ],
        ),
        (
            Marks {
                written_moved: Default::default(),
                ..moved()
            },
            [
                (Item::Row(0), Class::Unclassified),
                (Item::Cursor, Class::Displaced),
            ],
        ),
        (
            Marks {
                cursor_moved: false,
                ..moved()
            },
            [
                (Item::Row(0), Class::Displaced),
                (Item::Cursor, Class::Unclassified),
            ],
        ),
    ] {
        assert_eq!(classes(&ours, &theirs, &none, &mut marks), expected);
    }
    // The cursors meet: no longer moved; a point that matches fully ends
    // the lines and the drift too.
    let mut marks = moved();
    let mut met = theirs.clone();
    met.cursor = ours.cursor;
    classes(&ours, &met, &none, &mut marks);
    assert!(!marks.cursor_moved && !marks.written_moved.is_empty());
    classes(&ours, &ours, &none, &mut marks);
    assert!(marks.written_moved.is_empty() && marks.drift == 0);
}

#[test]
fn a_moved_line_is_displaced_only_as_far_as_the_drift_reaches() {
    // A line written while the cursor was moved: what differs must be what
    // a move of at most the drift's columns makes of it.
    let ours = shot(false, vec![row(false, narrow("abcdX=ef"))], 1);
    let none = BTreeMap::new();
    for (theirs, drift, expected) in [
        // Moved 2 right: 2 cells open, 2 written over at the end.
        ("abcdefgh", 2, Class::Displaced),
        ("ab  cdX=", 2, Class::Displaced),
        ("ab  cdX=", 1, Class::Unclassified),
        // Moved 1 left across the row.
        ("bcdX=ef ", 1, Class::Displaced),
        // Not a move: the same columns, other cells.
        ("abcdY=ef", 4, Class::Displaced),
        ("abcdY=ef", 0, Class::Unclassified),
        ("zzzzzzzz", 3, Class::Unclassified),
    ] {
        let theirs = shot(false, vec![row(false, narrow(theirs))], 1);
        let mut marks = Marks {
            written_moved: [((false, id(0)), drift)].into(),
            drift,
            ..Marks::default()
        };
        assert_eq!(
            classes(&ours, &theirs, &none, &mut marks),
            [(Item::Row(0), expected)],
            "{theirs:?} {drift}"
        );
    }
}

#[test]
fn a_moved_cursor_alone_does_not_excuse_a_line_one_side_holds() {
    // Ours holds a line xterm's history, under its limit, does not: no
    // logical line and no limit accounts for it, whatever moved.
    let ours = shot(
        false,
        vec![row(false, narrow("top ")), row(false, narrow("ab  "))],
        1,
    );
    let theirs = shot(false, vec![row(false, narrow("ab  "))], 1);
    let none = BTreeMap::new();
    for mut marks in [
        Marks {
            cursor_moved: true,
            displaced: true,
            drift: 4,
            ..Marks::default()
        },
        Marks {
            written_moved: [((false, id(0)), 4), ((false, id(1)), 4)].into(),
            displaced: true,
            drift: 4,
            ..Marks::default()
        },
        Marks::default(),
    ] {
        let found = classes(&ours, &theirs, &none, &mut marks);
        assert_eq!(
            found,
            [
                (Item::Row(1), Class::Unclassified),
                (Item::History, Class::Unclassified)
            ],
            "{marks:?}"
        );
    }
}

#[test]
fn history_rows_are_read_from_the_top_when_the_two_sides_scrolled_apart() {
    // xterm scrolled once more after a width moved the cursor: both
    // histories start at the same line, so ours `two` meets xterm's second
    // line, not the one as far from the end.
    let screen = || row(false, narrow("    "));
    let ours = shot(
        false,
        vec![
            row(false, narrow("one ")),
            row(false, narrow("two ")),
            screen(),
        ],
        1,
    );
    let none = BTreeMap::new();
    for (second, moved, expected) in [
        ("two ", true, Class::Displaced),
        ("six ", true, Class::Unclassified),
        ("two ", false, Class::Unclassified),
    ] {
        let theirs = shot(
            false,
            vec![
                row(false, narrow("one ")),
                row(false, narrow(second)),
                row(false, narrow("new ")),
                screen(),
            ],
            1,
        );
        let mut marks = Marks {
            cursor_moved: moved,
            ..Marks::default()
        };
        let found = classes(&ours, &theirs, &none, &mut marks);
        assert_eq!(
            found.iter().find(|found| found.0 == Item::Row(1)),
            Some(&(Item::Row(1), expected)),
            "{second} {moved}"
        );
    }
}

#[test]
fn displacement_takes_extra_lines_off_the_alternate_buffer() {
    // The alternate buffer keeps no history: a line ours holds above the
    // same screen was scrolled off xterm's.
    let ours = shot(
        true,
        vec![row(false, narrow("top")), row(false, narrow("ab "))],
        2,
    );
    for (alt, expected) in [(true, Class::Displaced), (false, Class::Unclassified)] {
        let mut ours = ours.clone();
        ours.alt = alt;
        let theirs = Shot {
            alt,
            ..shot(
                true,
                vec![row(false, narrow("ab ")), row(false, narrow("   "))],
                2,
            )
        };
        let mut marks = Marks {
            displaced: true,
            ..Marks::default()
        };
        let found = classes(&ours, &theirs, &BTreeMap::new(), &mut marks);
        assert!(
            found.iter().all(|(_, class)| *class == expected),
            "alt {alt}: {found:?}"
        );
    }
}

#[test]
fn a_cursor_report_follows_a_displaced_cursor() {
    let ours = shot(false, vec![row(false, narrow("ab  "))], 1);
    let mut theirs = ours.clone();
    theirs.cursor = at(1, 0);
    let mut ours = ours;
    (ours.replies, theirs.replies) = (b"\x1b[1;1R".to_vec(), b"\x1b[1;2R".to_vec());
    let mut marks = Marks {
        cursor_moved: true,
        drift: 1,
        ..Marks::default()
    };
    let found = classes(&ours, &theirs, &BTreeMap::new(), &mut marks);
    assert_eq!(
        found,
        [
            (Item::Cursor, Class::Displaced),
            (Item::Replies, Class::Displaced)
        ]
    );
}

#[test]
fn a_c1_control_places_nothing_apart() {
    // CSI as a C1 code point moves the cursor; xterm's width of it is 0,
    // but it is never printed.
    let stream = Stream {
        cols: 4,
        rows: 1,
        scrollback: 10,
        steps: vec![Step::Bytes("\u{9b}2Cx".as_bytes().to_vec()), Step::Quiet],
    };
    let found = altered(&stream, widths("\u{9b}", &[('\u{9b}', 0)]), |theirs| {
        theirs.cursor.x = 0;
    });
    assert_eq!(found, [(Item::Cursor, Class::Unclassified)]);
}

/// The classes `run` gives `stream`, a quiet point last, when xterm's
/// snapshots are ours, the last with `alter` applied.
fn altered(
    stream: &Stream,
    widths: BTreeMap<char, u8>,
    alter: impl FnOnce(&mut Shot),
) -> Vec<(Item, Class)> {
    let mut em = super::emulator(stream, palette());
    let mut points = Vec::new();
    for (index, step) in stream.steps.iter().enumerate() {
        match step {
            Step::Bytes(bytes) => props::feed(&mut em, bytes).expect("process reads it all"),
            Step::Resize(cols, rows) => em.resize(*cols, *rows),
            Step::Quiet => points.push((index, super::shot(&mut em))),
        }
    }
    let (_, theirs) = points.last_mut().expect("a quiet point last");
    alter(theirs);
    let reference = Reference {
        widths,
        error: None,
        points,
    };
    run(stream, &reference, palette())
        .divergences
        .into_iter()
        .map(|divergence| (divergence.item, divergence.class))
        .collect()
}

#[test]
fn a_width_marks_the_cursor_and_the_line_it_writes_as_moved() {
    // 👍 is a column in xterm's Unicode 6: what the cursor writes after it
    // lands a column apart, even where nothing on the screen shows the
    // shift; other cells, or a cursor further off, it does not explain.
    for (written, their_row, back, expected) in [
        ("👍", " xy ", 1, Class::Displaced),
        ("👍", "zzzz", 1, Class::Unclassified),
        ("ab", " xy ", 1, Class::Unclassified),
    ] {
        let stream = Stream {
            cols: 4,
            rows: 1,
            scrollback: 10,
            steps: vec![bytes(&format!("{written}\x1b[2Kxy")), Step::Quiet],
        };
        let found = altered(&stream, widths("👍", &[('👍', 1)]), |theirs| {
            theirs.lines[0] = row(false, narrow(their_row));
            theirs.cursor.x -= back;
        });
        assert_eq!(
            found,
            [(Item::Row(0), expected), (Item::Cursor, expected)],
            "{written} {their_row:?}"
        );
    }
}

#[test]
fn only_what_reaches_print_moves_the_cursor() {
    // A mark beside a difference the widths do not make: in a title, in a
    // DCS, or printed where both sides measure it alike. The SGR, the CUF
    // and the row stay unclassified.
    let mark = widths("\u{301}😀", &[('😀', 1)]);
    for (written, alter) in [
        ("\x1b]0;😀\x07\x1b[7mAB\x1b[0m", "style"),
        ("\x1bP1$r😀\x1b\\\x1b[7mAB\x1b[0m", "style"),
        ("\x1b[7mAB\x1b[0m e\u{301}", "style"),
        ("e\u{301} \x1b[3CX", "cuf"),
    ] {
        let stream = Stream {
            cols: 10,
            rows: 2,
            scrollback: 10,
            steps: vec![bytes(written), Step::Quiet],
        };
        let found = altered(&stream, mark.clone(), |theirs| match alter {
            "style" => theirs.lines[0].cells[0].style = Style::default(),
            _ => {
                let cells = &mut theirs.lines[0].cells;
                let x = cells.remove(6);
                cells.insert(5, x);
                theirs.cursor.x -= 1;
            }
        });
        assert!(!found.is_empty(), "{written:?}");
        assert!(
            found.iter().all(|(_, class)| *class == Class::Unclassified),
            "{written:?}: {found:?}"
        );
    }
}

#[test]
fn rep_repeats_the_drift_of_what_it_repeats() {
    // 👍 and REP 2, erased: `wxyz` after them three columns apart, as far
    // as xterm's stands.
    for (repeat, erased, expected) in [
        ("\x1b[2b", 6, Class::Displaced),
        ("", 2, Class::Unclassified),
    ] {
        let stream = Stream {
            cols: 14,
            rows: 1,
            scrollback: 10,
            steps: vec![
                bytes(&format!("a👍{repeat}wxyz\r\x1b[C\x1b[{erased}X")),
                Step::Quiet,
            ],
        };
        let found = altered(&stream, widths("👍", &[('👍', 1)]), |theirs| {
            let cells = &mut theirs.lines[0].cells;
            let w = cells
                .iter()
                .position(|cell| cell.chars == ['w'])
                .expect("w");
            cells[w..w + 7].rotate_right(3);
        });
        assert_eq!(found, [(Item::Row(0), expected)], "{repeat:?}");
    }
}

/// A stream of 3 columns, `rows` high, through `steps`, then a point.
fn alt_stream(rows: usize, steps: &[Step]) -> Stream {
    let mut steps = steps.to_vec();
    steps.push(Step::Quiet);
    Stream {
        cols: 3,
        rows,
        scrollback: 10,
        steps,
    }
}

fn bytes(text: &str) -> Step {
    Step::Bytes(text.as_bytes().to_vec())
}

const KEPT: Improvement = Improvement::AltKeepsNoHistory;

#[test]
fn xterm_s_alternate_buffer_keeps_lines_only_if_made_shorter_while_hidden() {
    // xterm keeps `1`, scrolled off its alternate screen, above it.
    let print = bytes("\x1b[?1049h1\r\n2\r\n3");
    for (stream, expected) in [
        (
            alt_stream(4, &[Step::Resize(3, 2), print.clone()]),
            Class::Improvement(KEPT),
        ),
        (
            alt_stream(2, std::slice::from_ref(&print)),
            Class::Unclassified,
        ),
        (
            alt_stream(
                4,
                &[
                    bytes("\x1b[?1049h"),
                    Step::Resize(3, 2),
                    bytes("1\r\n2\r\n3"),
                ],
            ),
            Class::Unclassified,
        ),
    ] {
        let found = altered(&stream, BTreeMap::new(), |theirs| {
            theirs.lines.insert(0, row(false, narrow("1  ")));
            theirs.history = 1;
        });
        assert_eq!(
            found,
            [(Item::Row(2), expected), (Item::History, expected)],
            "{stream:?}"
        );
    }
}

#[test]
fn kept_alternate_lines_come_back_down_only_with_rows() {
    // Given a row more, xterm brings `1` back down over its screen.
    let print = bytes("\x1b[?1049h1\r\n2\r\n3");
    let kept = Class::Improvement(KEPT);
    for (stream, expected) in [
        (
            alt_stream(4, &[Step::Resize(3, 2), print.clone(), Step::Resize(3, 3)]),
            kept,
        ),
        // Never made shorter.
        (
            alt_stream(2, &[print.clone(), Step::Resize(3, 3)]),
            Class::Unclassified,
        ),
        // Made shorter while shown: xterm's limit follows.
        (
            alt_stream(
                4,
                &[
                    bytes("\x1b[?1049h"),
                    Step::Resize(3, 2),
                    bytes("1\r\n2\r\n3"),
                    Step::Resize(3, 3),
                ],
            ),
            Class::Unclassified,
        ),
        // Left after it was made shorter while hidden: xterm's limit is
        // the rows again.
        (
            alt_stream(
                2,
                &[
                    Step::Resize(3, 4),
                    Step::Resize(3, 2),
                    bytes("\x1b[?1049h"),
                    bytes("\x1b[?1049l"),
                    print.clone(),
                    Step::Resize(3, 3),
                ],
            ),
            Class::Unclassified,
        ),
        // No rows given.
        (
            alt_stream(4, &[Step::Resize(3, 2), print.clone(), Step::Resize(4, 2)]),
            Class::Unclassified,
        ),
    ] {
        let found = altered(&stream, BTreeMap::new(), |theirs| {
            let screen = theirs.lines.len() - theirs.history;
            for (index, text) in ["1", "2", "3"].into_iter().enumerate().take(screen) {
                let mut cells = narrow(text);
                cells.resize(theirs.lines[index].cells.len(), cell("", 1));
                theirs.lines[theirs.history + index] = row(false, cells);
            }
            theirs.cursor.y = screen - 1;
        });
        assert!(!found.is_empty(), "{stream:?}");
        assert!(
            found.iter().all(|(_, class)| *class == expected),
            "{stream:?}: {found:?}"
        );
    }
}

/// The drift the reader finds in `bytes`, xterm measuring as `widths`.
fn drift_of(bytes: &str, widths: &BTreeMap<char, u8>) -> usize {
    let rules = Rules { widths };
    let mut printed = Printed::default();
    let mut reader = Reader::new();
    let mut rest = bytes.as_bytes();
    while !rest.is_empty() {
        let (read, _) = reader.read(rest, &rules, &mut printed);
        rest = &rest[read..];
    }
    printed.drift
}

#[test]
fn a_zero_width_code_point_with_nothing_to_join_takes_a_column_in_xterm() {
    // xterm joins a zero-width code point only to a cell its join state
    // names; after a sequence it names none, and a ZWJ takes a column where
    // Ink drops it.
    let zwj = widths("\u{200d}", &[('\u{200d}', 0)]);
    assert_eq!(drift_of("a\u{200d}", &zwj), 0);
    assert_eq!(drift_of("a\x1b[m\u{200d}", &zwj), 1);
    assert_eq!(drift_of("a\r\u{200d}", &zwj), 1);
}

#[test]
fn a_cluster_that_grows_and_narrows_back_drifts_as_its_widest() {
    // ❤ and VS16 are two columns to Ink, one to xterm: a cluster that
    // takes a ZWJ after them and narrows back has already wrapped as the
    // wider one.
    let heart = widths("❤\u{fe0f}\u{200d}", &[('❤', 1)]);
    let ink = |text: &str| width::span(text, usize::MAX);
    assert_eq!(ink("❤"), 1);
    assert_eq!(ink("❤\u{fe0f}"), 2);
    assert_eq!(drift_of("❤\u{fe0f}", &heart), 1);
    assert_eq!(
        drift_of("❤\u{fe0f}\u{200d}", &heart),
        ink("❤\u{fe0f}")
            .abs_diff(1)
            .max(ink("❤\u{fe0f}\u{200d}").abs_diff(1))
    );
    assert_eq!(drift_of("❤\u{fe0f}\u{200d}", &heart), 1);
}

#[test]
fn an_ascii_byte_after_a_prepend_drifts_with_its_cluster() {
    // U+0600 is a prepended mark: Ink groups the ASCII byte after it into
    // its cluster, xterm gives the mark a column and the byte another.
    let prepend = widths("\u{600}", &[('\u{600}', 0)]);
    let ink = width::span("\u{600}x", usize::MAX);
    assert_eq!(drift_of("\u{600}x", &prepend), ink.abs_diff(2));
    assert_ne!(
        drift_of("\u{600}x", &prepend),
        drift_of("\u{600}", &prepend)
    );
}

#[test]
fn alternate_marks_follow_their_lines_through_a_resize() {
    // Alternate lines are numbered by where they stand: a resize that
    // moves the cursor's line two up moves every alternate mark with it,
    // drops the ones it takes above the screen, and leaves the main
    // buffer's alone.
    let mut marks = Marks {
        written_moved: [((true, id(5)), 1), ((true, id(1)), 1), ((false, id(5)), 1)].into(),
        sgr59: [(true, id(6)), (false, id(6))].into(),
        tainted: [((true, id(4)), 0)].into(),
        alt_shifts: [(id(5), 2), (id(0), 1)].into(),
        ..Marks::default()
    };
    marks.follow_alt_lines(LineNo(2), -2);
    assert_eq!(
        marks.written_moved,
        [((false, id(5)), 1), ((true, id(3)), 1)].into()
    );
    assert_eq!(marks.sgr59, [(false, id(6)), (true, id(4))].into());
    assert_eq!(marks.tainted, [((true, id(2)), 0)].into());
    assert_eq!(marks.alt_shifts, [(id(3), 2)].into());
}

#[test]
fn a_side_whose_first_row_continues_a_line_pairs_what_it_still_holds() {
    // xterm's history lost the start of `abcdefgh` (scrolled off, or ED 3
    // took it): its first held row continues the line, so only the end
    // pairs. A first row that starts a line is a line of its own.
    let ours = shot(
        false,
        vec![
            row(false, narrow("abcd")),
            row(true, narrow("efgh")),
            row(false, narrow("    ")),
        ],
        1,
    );
    for (wrapped, expected) in [(true, Class::Displaced), (false, Class::Unclassified)] {
        let theirs = shot(
            false,
            vec![row(wrapped, narrow("efgh")), row(false, narrow("    "))],
            1,
        );
        let mut marks = Marks {
            displaced: true,
            ..Marks::default()
        };
        let found = classes(&ours, &theirs, &BTreeMap::new(), &mut marks);
        assert!(!found.is_empty());
        assert!(
            found.iter().all(|(_, class)| *class == expected),
            "wrapped {wrapped}: {found:?}"
        );
    }
}

#[test]
fn an_empty_line_one_side_holds_is_passed_over_as_far_as_the_drift() {
    // A width wrapped a line onto a row more on ours: an empty line stands
    // where xterm's has none. The drift's rows may be passed over, no more.
    let lines = |texts: [&str; 4]| texts.map(|text| row(false, narrow(text))).to_vec();
    let ours = shot(false, lines(["ab  ", "    ", "    ", "cd  "]), 4);
    let theirs = shot(false, lines(["ab  ", "cd  ", "    ", "    "]), 4);
    for (drift, expected) in [(2, Class::Displaced), (1, Class::Unclassified)] {
        let mut marks = Marks {
            displaced: true,
            drift,
            ..Marks::default()
        };
        let found = classes(&ours, &theirs, &BTreeMap::new(), &mut marks);
        assert_eq!(
            found,
            [(Item::Row(2), expected), (Item::Row(0), expected)],
            "drift {drift}"
        );
    }
}

#[test]
fn a_wide_head_facing_a_blank_is_not_widths_when_both_sides_measure_it_alike() {
    // 中 is two columns on both sides: standing a column apart is no width
    // of theirs to excuse.
    let ours = shot(
        false,
        vec![row(false, vec![cell("中", 2), cell("", 0), cell("a", 1)])],
        1,
    );
    let theirs = shot(
        false,
        vec![row(false, vec![cell("a", 1), cell("中", 2), cell("", 0)])],
        1,
    );
    let found = classes(&ours, &theirs, &widths("中", &[]), &mut Marks::default());
    assert_eq!(found, [(Item::Row(0), Class::Unclassified)]);
}

#[test]
fn wide_pair_hygiene_takes_xterm_s_orphan_tail_and_its_blanked_tail() {
    // xterm leaves a tail with no head where ours has a blank, and blanks
    // the tail of a pair ours holds whole; any other cell is no hygiene.
    let hygiene = Class::Improvement(Improvement::WidePairHygiene);
    let pair = || vec![cell("中", 2), cell("", 0)];
    for (mine, xterm, expected) in [
        (
            narrow("a b"),
            vec![cell("a", 1), cell("", 0), cell("b", 1)],
            hygiene,
        ),
        (
            [pair(), narrow("b")].concat(),
            [vec![cell("中", 2)], narrow(" b")].concat(),
            hygiene,
        ),
        (
            [pair(), narrow("b")].concat(),
            [vec![cell("文", 2)], narrow(" b")].concat(),
            Class::Unclassified,
        ),
    ] {
        let ours = shot(false, vec![row(false, mine)], 1);
        let theirs = shot(false, vec![row(false, xterm)], 1);
        let found = classes(&ours, &theirs, &widths("中文", &[]), &mut Marks::default());
        assert_eq!(found, [(Item::Row(0), expected)]);
    }
}

#[test]
fn reflow_counts_the_cells_a_left_shift_brought_back_into_view() {
    // The alternate screen was 2 columns at its narrowest, then a DCH of 2
    // moved its row left: xterm's `ef`, kept past the cut, now stands at
    // columns 2 and 3, where ours has blanks.
    let ours = shot(true, vec![row(false, narrow("cd  "))], 1);
    let theirs = shot(true, vec![row(false, narrow("cdef"))], 1);
    for (shift, expected) in [(2, Class::Reflow), (0, Class::Unclassified)] {
        let mut marks = Marks {
            narrowest: Some(4),
            alt_shifts: [(id(0), shift)].into(),
            ..Marks::default()
        };
        let found = classes(&ours, &theirs, &BTreeMap::new(), &mut marks);
        assert_eq!(found, [(Item::Row(0), expected)], "shift {shift}");
    }
}

#[test]
fn ed1_s_mark_holds_through_the_reflow_that_rewraps_its_line() {
    // xterm's ED 1 left a wrapped flag apart, and a width change rewrapped
    // the lines it joins: what differs since is the improvement's.
    let ours = shot(
        false,
        vec![row(false, narrow("ab")), row(false, narrow("  "))],
        1,
    );
    let theirs = shot(false, vec![row(false, narrow("  "))], 1);
    for (reflowed, expected) in [
        (true, Class::Improvement(Improvement::Ed1WrapBelowCursor)),
        (false, Class::Unclassified),
    ] {
        let mut marks = Marks {
            ed1_reflowed: reflowed,
            ..Marks::default()
        };
        let found = classes(&ours, &theirs, &BTreeMap::new(), &mut marks);
        assert!(!found.is_empty());
        assert!(
            found.iter().all(|(_, class)| *class == expected),
            "{reflowed}: {found:?}"
        );
    }
}

#[test]
fn kept_alternate_lines_do_not_excuse_a_cursor_moved_along_its_row() {
    // xterm's alternate buffer brought lines back down, but this row and
    // cursor stand apart along the row (CUF one too far), not rows lower.
    let ours = shot(
        true,
        vec![row(false, narrow("a X ")), row(false, narrow("    "))],
        2,
    );
    let mut theirs = shot(
        true,
        vec![row(false, narrow("a  X")), row(false, narrow("    "))],
        2,
    );
    let mut ours = ours;
    ours.cursor = at(3, 0);
    theirs.cursor = at(4, 0);
    let mut marks = Marks {
        alt_brought_back: true,
        ..Marks::default()
    };
    let found = classes(&ours, &theirs, &BTreeMap::new(), &mut marks);
    assert_eq!(
        found,
        [
            (Item::Row(1), Class::Unclassified),
            (Item::Cursor, Class::Unclassified)
        ]
    );
}

// --- su-to-history ---------------------------------------------------------

/// Narrow rows, each a line, on a screen of the last two.
fn lines_of(texts: &[&str]) -> Shot {
    let lines = texts.iter().map(|text| row(false, narrow(text))).collect();
    shot(false, lines, 2)
}

const SU: Class = Class::Improvement(Improvement::SuToHistory);

/// Marks naming our lines `sent` (one row a line, as in `lines_of`) as
/// sent into the history by an SU.
fn su_sent(sent: &[u64]) -> Marks {
    Marks {
        su_sent: sent.iter().map(|&line| LineNo(line)).collect(),
        ..Marks::default()
    }
}

/// The classes `classify` gives, in the order of their items.
fn sorted(mut found: Vec<(Item, Class)>) -> Vec<(Item, Class)> {
    found.sort_by_key(|(item, _)| format!("{item:?}"));
    found
}

#[test]
fn su_class_takes_out_only_the_lines_an_su_sent() {
    // Ours keeps `s` and `t`, scrolled off by SU; xterm's history is `a`.
    let ours = lines_of(&["a", "s", "t", "x", "y"]);
    let theirs = |history: &str, last: &str| lines_of(&[history, "x", last]);
    let all = |class| {
        vec![
            (Item::Row(4), class),
            (Item::Row(3), class),
            (Item::Row(2), class),
            (Item::History, class),
        ]
    };
    for (theirs, sent, expected) in [
        (theirs("a", "y"), &[1, 2][..], all(SU)),
        (theirs("a", "y"), &[1], all(Class::Unclassified)),
        (theirs("a", "y"), &[], all(Class::Unclassified)),
        (theirs("b", "y"), &[1, 2], all(Class::Unclassified)),
        (
            theirs("a", "z"),
            &[1, 2],
            [vec![(Item::Row(0), Class::Unclassified)], all(SU)].concat(),
        ),
    ] {
        let found = classes(&ours, &theirs, &BTreeMap::new(), &mut su_sent(sent));
        assert_eq!(sorted(found), sorted(expected), "sent {sent:?}");
    }
}

#[test]
fn su_class_pairs_every_line_no_su_sent() {
    // `s` was sent by SU; above it ours has one `$` more than xterm, or `q`
    // where xterm has a second `$`.
    for (ours, theirs) in [
        (["$", "$", "s", "x", "y"], vec!["$", "x", "y"]),
        (["$", "q", "s", "x", "y"], vec!["$", "$", "x", "y"]),
    ] {
        let found = classes(
            &lines_of(&ours),
            &lines_of(&theirs),
            &BTreeMap::new(),
            &mut su_sent(&[2]),
        );
        assert!(
            found.iter().all(|(_, class)| *class == Class::Unclassified),
            "{ours:?}: {found:?}"
        );
    }
}

#[test]
fn su_class_takes_xterm_s_older_lines_only_where_ours_is_at_its_limit() {
    // xterm's history holds `0` and `1` above ours, whose SU sent `s` and
    // `t`; the limit is 10 rows.
    let with_screen = |history: &[&str]| lines_of(&[history, &["x", "y"]].concat());
    let digits = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];
    let theirs = with_screen(&digits);
    let full = with_screen(&[&digits[2..], &["s", "t"]].concat());
    let theirs_short = with_screen(&digits[..9]);
    let short = with_screen(&[&digits[2..9], &["s", "t"]].concat());
    // No SU: ours lost `0` and `1` all the same.
    let theirs_more = with_screen(&[&digits[..], &["s", "t"]].concat());
    for (ours, theirs, sent, expected) in [
        (&full, &theirs, &[8, 9][..], SU),
        (&full, &theirs, &[], Class::Unclassified),
        (&short, &theirs_short, &[7, 8], Class::Unclassified),
        (&full, &theirs_more, &[], Class::Unclassified),
    ] {
        let found = classes(ours, theirs, &BTreeMap::new(), &mut su_sent(sent));
        assert!(!found.is_empty());
        assert!(
            found.iter().all(|(_, class)| *class == expected),
            "sent {sent:?}: {found:?}"
        );
    }
}

#[test]
fn only_an_su_counts_rows_into_the_history() {
    // xterm's history is ours with the two rows the scroll sent taken out.
    for (bytes, expected) in [
        ("a\r\nb\r\nc\x1b[2S", SU),
        ("a\r\nb\r\nc\n\n", Class::Unclassified),
    ] {
        let stream = Stream {
            cols: 3,
            rows: 3,
            scrollback: 10,
            steps: vec![self::bytes(bytes), Step::Quiet],
        };
        let found = altered(&stream, BTreeMap::new(), |theirs| {
            theirs.lines.drain(..2);
            theirs.history = 0;
        });
        assert!(!found.is_empty());
        assert!(
            found.iter().all(|(_, class)| *class == expected),
            "{bytes:?}: {found:?}"
        );
    }
}

#[test]
fn an_su_below_a_top_margin_sends_no_line_into_the_history() {
    // The SU drops `b`; then a line feed sends `a` into the history, which
    // xterm's does not hold.
    let stream = Stream {
        cols: 3,
        rows: 3,
        scrollback: 10,
        steps: vec![
            bytes("a\r\nb\r\nc\x1b[2;3r\x1b[S\x1b[r\x1b[3;1H\n"),
            Step::Quiet,
        ],
    };
    let found = altered(&stream, BTreeMap::new(), |theirs| {
        theirs.lines.remove(0);
        theirs.history = 0;
    });
    assert!(!found.is_empty());
    assert!(
        found.iter().all(|(_, class)| *class == Class::Unclassified),
        "{found:?}"
    );
}

// --- continuation-cut ------------------------------------------------------

const CUT: Class = Class::Improvement(Improvement::ContinuationCut);

/// Marks of rows parted, moved by line edits or in a region set, on a
/// screen `widths` wide since, and of a width change since when
/// `reflowed`.
fn parted(moved: bool, region: bool, reflowed: bool, widths: &[usize]) -> Marks {
    Marks {
        rows_moved: moved,
        region_set: region,
        moved_reflowed: reflowed,
        parted_widths: widths.iter().copied().collect(),
        ..Marks::default()
    }
}

#[test]
fn continuation_cut_needs_parted_rows_and_only_xterm_s_flag_apart() {
    let ours = |text: &str| {
        shot(
            false,
            vec![row(false, narrow("ab  ")), row(false, narrow(text))],
            2,
        )
    };
    let theirs = |wrapped: bool, text: &str| {
        shot(
            false,
            vec![row(false, narrow("ab  ")), row(wrapped, narrow(text))],
            2,
        )
    };
    for (ours, theirs, marks, expected) in [
        (
            ours("cd  "),
            theirs(true, "cd  "),
            parted(true, false, false, &[4]),
            CUT,
        ),
        (
            ours("cd  "),
            theirs(true, "cd  "),
            parted(false, true, false, &[4]),
            CUT,
        ),
        (
            ours("cd  "),
            theirs(true, "cd  "),
            Marks::default(),
            Class::Unclassified,
        ),
        (
            ours("cd  "),
            theirs(true, "ce  "),
            parted(true, false, false, &[4]),
            Class::Unclassified,
        ),
        // Blanks moved the text along, on either side.
        (
            ours("cd  "),
            theirs(true, "  cd"),
            parted(true, false, false, &[4]),
            Class::Unclassified,
        ),
        (
            ours("  cd"),
            theirs(true, "cd  "),
            parted(true, false, false, &[4]),
            Class::Unclassified,
        ),
        // Ours continuing where xterm's does not is no cut.
        (
            theirs(true, "cd  "),
            ours("cd  "),
            parted(true, false, false, &[4]),
            Class::Unclassified,
        ),
    ] {
        let mut marks = marks;
        assert_eq!(
            classes(&ours, &theirs, &BTreeMap::new(), &mut marks),
            [(Item::Row(0), expected)]
        );
    }
}

#[test]
fn a_width_change_after_a_cut_takes_what_xterm_s_join_moved() {
    // `de` was parted from `abc` 3 columns wide; at 4 xterm joins them.
    let mut ours = shot(
        false,
        vec![row(false, narrow("abc ")), row(false, narrow("de  "))],
        2,
    );
    let mut theirs = shot(
        false,
        vec![row(false, narrow("abcd")), row(true, narrow("e   "))],
        2,
    );
    ours.cursor = at(2, 1);
    theirs.cursor = at(1, 1);
    // Before the width change the rows differ in their cells; after it,
    // `de` must start where a row 3 wide ends.
    for (reflowed, widths, expected) in [
        (true, &[3, 4][..], CUT),
        (false, &[3], Class::Unclassified),
        (true, &[2, 4], Class::Unclassified),
    ] {
        let mut marks = parted(true, false, reflowed, widths);
        assert_eq!(
            classes(&ours, &theirs, &BTreeMap::new(), &mut marks),
            [
                (Item::Row(1), expected),
                (Item::Row(0), expected),
                (Item::Cursor, expected)
            ],
            "{reflowed} {widths:?}"
        );
    }
}

#[test]
fn a_join_takes_an_empty_line_as_a_row_of_blanks() {
    // Ours holds `ab`, an empty line and `cd` apart, 2 columns wide; xterm
    // joins them at 6, the empty line a row of blanks.
    let ours = shot(
        false,
        vec![
            row(false, narrow("ab    ")),
            row(false, narrow("      ")),
            row(false, narrow("cd    ")),
        ],
        3,
    );
    let theirs = |rows: [&str; 3]| {
        shot(
            false,
            rows.iter().map(|text| row(false, narrow(text))).collect(),
            3,
        )
    };
    for (theirs, expected) in [
        (theirs(["ab  cd", "      ", "      "]), CUT),
        // No row for the empty line.
        (theirs(["abcd  ", "      ", "      "]), Class::Unclassified),
        // `cd` above it.
        (theirs(["ab    ", "cd    ", "      "]), Class::Unclassified),
    ] {
        let mut marks = parted(true, false, true, &[2, 6]);
        let found = classes(&ours, &theirs, &BTreeMap::new(), &mut marks);
        assert!(!found.is_empty());
        assert!(
            found.iter().all(|(_, class)| *class == expected),
            "{found:?}"
        );
    }
}

#[test]
fn a_join_keeps_the_leading_blanks_of_the_line_it_joins() {
    // `  cd` was parted from `ab` 4 columns wide; xterm joins them at 8.
    let ours = shot(
        false,
        vec![
            row(false, narrow("ab      ")),
            row(false, narrow("  cd    ")),
        ],
        2,
    );
    let theirs = |joined: &str| {
        shot(
            false,
            vec![row(false, narrow(joined)), row(false, narrow("        "))],
            2,
        )
    };
    for (theirs, expected) in [
        (theirs("ab    cd"), CUT),
        // The blanks of a row 4 wide, without `  cd`'s own.
        (theirs("ab  cd  "), Class::Unclassified),
    ] {
        let mut marks = parted(true, false, true, &[4, 8]);
        let found = classes(&ours, &theirs, &BTreeMap::new(), &mut marks);
        assert_eq!(found, [(Item::Row(1), expected), (Item::Row(0), expected)]);
    }
}

#[test]
fn a_join_skips_the_lines_an_su_sent() {
    // SU sent `s` into our history, which xterm's dropped; `cd` was parted
    // from `ab` 2 columns wide, which xterm joins at 4.
    let ours = shot(
        false,
        vec![
            row(false, narrow("s   ")),
            row(false, narrow("ab  ")),
            row(false, narrow("cd  ")),
        ],
        2,
    );
    let theirs = shot(
        false,
        vec![row(false, narrow("abcd")), row(false, narrow("    "))],
        2,
    );
    let items = |history, screen| {
        vec![
            (Item::Row(2), history),
            (Item::Row(1), screen),
            (Item::Row(0), screen),
            (Item::History, history),
        ]
    };
    for (sent, expected) in [
        (&[0][..], items(SU, CUT)),
        (&[], items(Class::Unclassified, Class::Unclassified)),
    ] {
        let mut marks = Marks {
            su_sent: sent.iter().map(|&line| LineNo(line)).collect(),
            ..parted(true, false, true, &[2, 4])
        };
        let found = classes(&ours, &theirs, &BTreeMap::new(), &mut marks);
        assert_eq!(found, expected, "{sent:?}");
    }
}

/// The classes `run` gives a stream 4 by 4 of `steps` and a quiet point,
/// where xterm's last snapshot continues screen row 2 and is otherwise
/// ours.
fn row_2_continued(steps: Vec<Step>) -> Vec<(Item, Class)> {
    let mut steps = steps;
    steps.push(Step::Quiet);
    let stream = Stream {
        cols: 4,
        rows: 4,
        scrollback: 10,
        steps,
    };
    altered(&stream, BTreeMap::new(), |theirs| {
        let at = theirs.history + 2;
        theirs.lines[at].wrapped = true;
    })
}

#[test]
fn rows_move_by_line_edits_and_stay_parted_in_a_region_past_a_match() {
    for (steps, expected) in [
        // `efgh` comes to stand under `y`; xterm's still continues.
        (vec![bytes("x\r\ny\r\nabcdefgh\x1b[3;1H\x1b[M")], CUT),
        (vec![bytes("x\r\ny\r\nefgh")], Class::Unclassified),
        (
            vec![
                bytes("x\r\ny\r\nabcdefgh\x1b[3;4r"),
                Step::Quiet,
                bytes("\x1b[4;1H\n"),
            ],
            CUT,
        ),
    ] {
        assert_eq!(
            row_2_continued(steps.clone()),
            [(Item::Row(1), expected)],
            "{steps:?}"
        );
    }
}

#[test]
fn only_a_region_short_of_the_screen_parts_rows() {
    // A row lost its continuation where nothing moved rows: a region the
    // whole screen, or set back to it before a point matched.
    let lost = "x\r\ny\r\ncd";
    for (steps, expected) in [
        (vec![bytes(&format!("{lost}\x1b[2;4r"))], CUT),
        (vec![bytes(&format!("{lost}\x1b[1;3r"))], CUT),
        (vec![bytes(&format!("{lost}\x1b[r"))], Class::Unclassified),
        (
            vec![bytes(&format!("{lost}\x1b[1;4r"))],
            Class::Unclassified,
        ),
        (
            vec![bytes(&format!("{lost}\x1b[0;9r"))],
            Class::Unclassified,
        ),
    ] {
        assert_eq!(
            row_2_continued(steps.clone()),
            [(Item::Row(1), expected)],
            "{steps:?}"
        );
    }
    // A region set back to the screen, a point matching since.
    for back in [
        vec![bytes("\x1b[r")],
        vec![bytes("\x1b[!p")],
        vec![bytes("\x1bc")],
        vec![Step::Resize(4, 3), Step::Resize(4, 4)],
        vec![],
    ] {
        let mut steps = vec![bytes("\x1b[2;4r"), Step::Quiet];
        steps.extend(back.iter().cloned());
        steps.extend([Step::Quiet, bytes(lost)]);
        let expected = if back.is_empty() {
            CUT
        } else {
            Class::Unclassified
        };
        assert_eq!(
            row_2_continued(steps.clone()),
            [(Item::Row(1), expected)],
            "{steps:?}"
        );
    }
}

#[test]
fn ri_parts_rows_only_at_the_top_and_su_only_in_a_region() {
    let lost = "x\r\ny\r\ncd";
    for (bytes_, expected) in [
        (format!("{lost}\x1b[H\x1bM"), CUT),
        (format!("{lost}\x1b[3;1H\x1bM"), Class::Unclassified),
        (format!("{lost}\x1b[S"), Class::Unclassified),
    ] {
        assert_eq!(
            row_2_continued(vec![bytes(&bytes_)]),
            [(Item::Row(1), expected)],
            "{bytes_:?}"
        );
    }
}

#[test]
fn an_su_s_history_and_the_row_it_parts_are_both_improvements() {
    // SU in a region over rows 0 and 1 sends `x` into our history, which
    // xterm's drops, and parts `efgh`, which xterm's still continues.
    let stream = Stream {
        cols: 4,
        rows: 4,
        scrollback: 10,
        steps: vec![bytes("x\r\nabcdefgh\x1b[1;2r\x1b[S"), Step::Quiet],
    };
    let found = altered(&stream, BTreeMap::new(), |theirs| {
        theirs.lines.remove(0);
        theirs.history -= 1;
        theirs.lines[2].wrapped = true;
    });
    assert_eq!(
        sorted(found),
        sorted(vec![
            (Item::Row(4), SU),
            (Item::Row(1), CUT),
            (Item::History, SU)
        ])
    );
}

/// The classes `run` gives a stream 4 columns wide and `rows` high of
/// `text` and a quiet point, where xterm's last snapshot is ours with
/// `alter` applied to its screen row `row`.
fn screen_row_altered(
    rows: usize,
    text: &str,
    row: usize,
    alter: impl FnOnce(&mut Line),
) -> Vec<(Item, Class)> {
    let stream = Stream {
        cols: 4,
        rows,
        scrollback: 10,
        steps: vec![bytes(text), Step::Quiet],
    };
    altered(&stream, BTreeMap::new(), |theirs| {
        let at = theirs.history + row;
        alter(&mut theirs.lines[at]);
    })
}

#[test]
fn the_alternate_screen_s_first_row_parts_from_a_row_that_scrolled_off() {
    // A line feed, a wrap and SU scroll `abcd` off the alternate screen:
    // `efgh`, moved up to its top, starts a line of its own where xterm's
    // still continues the row that left. Only the flag may differ.
    for scroll in ["\n", "i", "\x1b[S"] {
        let text = format!("\x1b[?1049habcdefgh{scroll}");
        let continued = screen_row_altered(2, &text, 0, |line| line.wrapped = true);
        assert_eq!(continued, [(Item::Row(1), CUT)], "{scroll:?}");
        let other = screen_row_altered(2, &text, 0, |line| {
            line.wrapped = true;
            line.cells[3] = cell("x", 1);
        });
        assert_eq!(other, [(Item::Row(1), Class::Unclassified)], "{scroll:?}");
    }
}

#[test]
fn a_flag_lost_off_the_alternate_screen_s_first_row_stays_unclassified() {
    // xterm's row continues the row above where ours does not, and nothing
    // parted rows: on the alternate screen's second row, and on the main
    // screen's first, under no line or under one held in the history.
    for (text, row, from_end) in [
        ("\x1b[?1049hab\r\ncd", 1, 0),
        ("ab\r\ncd", 0, 1),
        ("x\r\nab\r\ncd", 0, 1),
    ] {
        assert_eq!(
            screen_row_altered(2, text, row, |line| line.wrapped = true),
            [(Item::Row(from_end), Class::Unclassified)],
            "{text:?}"
        );
    }
    // The alternate screen's only row continues the row a wrap scrolled
    // off; xterm's does not.
    assert_eq!(
        screen_row_altered(1, "\x1b[?1049habcde", 0, |line| line.wrapped = false),
        [(Item::Row(0), Class::Unclassified)]
    );
}
