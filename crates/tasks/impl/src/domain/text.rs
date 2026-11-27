//! What the board keeps of the text it is given, and how much of it: a title
//! on one line, a comment trimmed, a brief as written, a label as one word.
//! Pure functions — the board checks a change by them, and the page asks them
//! while a person types, for the counter and the refusal it would get. How
//! much a board holds is not bounded; what one field holds is.
//!
//! Each rule keeps what the page's own copy of the rules said, down to what
//! JavaScript counts as a space and how it sorts: a board an earlier build's
//! page wrote reads back here unchanged.

use std::borrow::Cow;
use std::cmp::Ordering;
use std::sync::LazyLock;

use regex::Regex;
use serde::Serialize;
use ts_rs::TS;
use unicode_normalization::UnicodeNormalization;

use super::refusal::{BlankField, CappedField, TaskRefusal};

/// The longest title, in characters.
pub const TITLE_MAX: usize = 120;
/// The longest brief, in characters.
pub const BODY_MAX: usize = 8192;
/// The longest comment, in characters.
pub const COMMENT_MAX: usize = 4000;
/// The most labels on one task — a few words, not a taxonomy.
pub const LABELS_MAX: usize = 5;
/// The longest label, in characters.
pub const LABEL_MAX: usize = 24;

impl CappedField {
    pub fn cap(self) -> usize {
        match self {
            CappedField::Title => TITLE_MAX,
            CappedField::Body => BODY_MAX,
            CappedField::Comment => COMMENT_MAX,
        }
    }
}

/// What JavaScript's `\s` and `trim` count as a space: Unicode's white space
/// less U+0085, plus U+FEFF.
fn is_space(c: char) -> bool {
    (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}'
}

/// `text` trimmed as JavaScript's `trim` does — every rule that trims what a
/// caller sent trims it so.
pub(super) fn trimmed(text: &str) -> &str {
    text.trim_matches(is_space)
}

/// A title as it is kept: one line — a run of spaces holding a line break
/// becomes one space — trimmed. The board, its rows and its log read a title
/// as a line.
pub fn kept_title(title: &str) -> String {
    let mut kept = String::with_capacity(title.len());
    let mut run = String::new();
    for c in title.chars() {
        if is_space(c) {
            run.push(c);
            continue;
        }
        flush(&mut kept, &mut run);
        kept.push(c);
    }
    flush(&mut kept, &mut run);
    trimmed(&kept).to_string()
}

fn flush(kept: &mut String, run: &mut String) {
    if run.contains(['\r', '\n']) {
        kept.push(' ');
    } else {
        kept.push_str(run);
    }
    run.clear();
}

/// A capped field's text as it is kept: a title on one line and trimmed, a
/// comment trimmed, a brief as written.
pub(super) fn kept(field: CappedField, text: &str) -> Cow<'_, str> {
    match field {
        CappedField::Title => Cow::Owned(kept_title(text)),
        CappedField::Body => Cow::Borrowed(text),
        CappedField::Comment => Cow::Borrowed(trimmed(text)),
    }
}

/// A capped field's length as it is kept, in the characters a person counts:
/// spaces at a title's or a comment's ends are not kept, so they never count;
/// a brief's do. The one measure the caps, the refusals and the counters read.
pub fn kept_length(field: CappedField, text: &str) -> usize {
    kept(field, text).chars().count()
}

/// What is wrong with a field kept as `kept`, `length` characters long, or
/// nothing: a title and a comment may not be blank, and none may pass its cap.
fn problem(field: CappedField, kept: &str, length: usize) -> Option<TaskRefusal> {
    let blank = match field {
        CappedField::Title => Some(BlankField::Title),
        CappedField::Comment => Some(BlankField::Comment),
        CappedField::Body => None,
    };
    if let Some(field) = blank.filter(|_| kept.is_empty()) {
        return Some(TaskRefusal::Blank { field });
    }
    (length > field.cap()).then_some(TaskRefusal::FieldCap { field, max: field.cap(), length })
}

/// What a person typing into a capped field is told of it: how long it is as
/// it would be kept, how long it may be, and what it would be refused for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "tasks/")]
pub struct Measure {
    #[ts(type = "number")]
    pub kept: usize,
    #[ts(type = "number")]
    pub cap: usize,
    pub problem: Option<TaskRefusal>,
}

/// The field kept once, measured, and judged by what was kept.
pub fn measure(field: CappedField, text: &str) -> Measure {
    let kept = kept(field, text);
    let length = kept.chars().count();
    Measure { kept: length, cap: field.cap(), problem: problem(field, &kept, length) }
}

/// What a person typing a label is told of it: the label as the board would
/// keep it, and what it would be refused for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "tasks/")]
pub struct LabelMeasure {
    pub kept: String,
    pub problem: Option<TaskRefusal>,
}

/// The label kept once, and judged by what was kept.
pub fn measure_label(raw: &str) -> LabelMeasure {
    let kept = normalize_label(raw);
    let problem = label_problem(&kept);
    LabelMeasure { kept, problem }
}

/// What is wrong with a title, or nothing.
pub fn title_problem(title: &str) -> Option<TaskRefusal> {
    measure(CappedField::Title, title).problem
}

/// What is wrong with a brief, or nothing.
pub fn body_problem(body: &str) -> Option<TaskRefusal> {
    measure(CappedField::Body, body).problem
}

/// What is wrong with a comment, or nothing.
pub fn comment_problem(body: &str) -> Option<TaskRefusal> {
    measure(CappedField::Comment, body).problem
}

/// A label as the board keeps it: in its compatibility-composed form (a
/// decomposed "café" and a full-width "２０２６" are their plain spelling),
/// trimmed, lowercased, every run of spaces, underscores and dashes one dash,
/// none at either end — "Copy Edit" is `copy-edit`.
pub fn normalize_label(raw: &str) -> String {
    let composed: String = raw.nfkc().collect();
    let lowered = trimmed(&composed).to_lowercase();
    let mut dashed = String::with_capacity(lowered.len());
    let mut in_run = false;
    for c in lowered.chars() {
        if is_space(c) || c == '_' || c == '-' {
            if !in_run {
                dashed.push('-');
            }
            in_run = true;
        } else {
            dashed.push(c);
            in_run = false;
        }
    }
    dashed.trim_matches('-').to_string()
}

/// A word in any script: it starts on a letter or digit and goes on in
/// letters, digits, the marks a script writes on them and the zero-width
/// joiners a script spells with — words joined by single dashes.
static LABEL_WORD: LazyLock<Regex> = LazyLock::new(|| {
    let start = r"[\p{Ll}\p{Lo}\p{N}]";
    let rest = r"[\p{Ll}\p{Lm}\p{Lo}\p{N}\p{M}\x{200C}\x{200D}]*";
    Regex::new(&format!("^{start}{rest}(?:-{start}{rest})*$")).expect("the label pattern compiles")
});

/// Builds the pattern labels are judged by now, so the first label a person
/// types is not kept waiting while it is built: once, at the app's start.
pub fn prepare_label_pattern() {
    LazyLock::force(&LABEL_WORD);
}

/// Why one label, already normalized, cannot be kept, or nothing.
fn label_problem(label: &str) -> Option<TaskRefusal> {
    (label.chars().count() > LABEL_MAX || !LABEL_WORD.is_match(label)).then(|| TaskRefusal::BadLabel { label: label.to_string(), max: LABEL_MAX })
}

/// The order labels are kept and listed in, as the page sorts text: by UTF-16
/// units, so a character beyond the basic plane sorts before U+E000–U+FFFF,
/// not after.
pub fn label_order(a: &str, b: &str) -> Ordering {
    a.encode_utf16().cmp(b.encode_utf16())
}

/// A task's labels as kept — normalized, each once, sorted as the page sorts
/// them, so a reordering is no edit — or why they cannot be.
pub fn normalize_labels(raw: &[String]) -> Result<Vec<String>, TaskRefusal> {
    let mut labels: Vec<String> = raw.iter().map(|label| normalize_label(label)).collect();
    labels.sort_by(|a, b| label_order(a, b));
    labels.dedup();
    if let Some(problem) = labels.iter().find_map(|label| label_problem(label)) {
        return Err(problem);
    }
    if labels.len() > LABELS_MAX {
        return Err(TaskRefusal::TooManyLabels { max: LABELS_MAX });
    }
    Ok(labels)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(raw: &[&str]) -> Result<Vec<String>, TaskRefusal> {
        normalize_labels(&raw.iter().map(|label| label.to_string()).collect::<Vec<_>>())
    }

    fn kept(raw: &[&str]) -> Vec<String> {
        labels(raw).expect("kept")
    }

    #[test]
    fn a_title_is_one_line_trimmed() {
        assert_eq!(kept_title("Line one\n  line two\r\n"), "Line one line two");
        assert_eq!(kept_title(" a\nb "), "a b");
        // Spaces with no line break in them stay as they are.
        assert_eq!(kept_title("a  b\tc"), "a  b\tc");
        // JavaScript's spaces: U+FEFF trims, U+0085 does not.
        assert_eq!(kept_title("\u{feff}a\u{feff}"), "a");
        assert_eq!(kept_title("\u{85}a"), "\u{85}a");
    }

    #[test]
    fn a_title_and_a_comment_refuse_blank_and_over_cap_text_and_a_brief_over_cap_text() {
        assert_eq!(title_problem("   "), Some(TaskRefusal::Blank { field: BlankField::Title }));
        assert_eq!(title_problem(&"x".repeat(TITLE_MAX + 1)), Some(TaskRefusal::FieldCap { field: CappedField::Title, max: TITLE_MAX, length: TITLE_MAX + 1 }));
        assert_eq!(title_problem(&"x".repeat(TITLE_MAX)), None);
        assert_eq!(body_problem(&"x".repeat(BODY_MAX + 1)), Some(TaskRefusal::FieldCap { field: CappedField::Body, max: BODY_MAX, length: BODY_MAX + 1 }));
        assert_eq!(body_problem(""), None, "a brief may be empty");
        assert_eq!(comment_problem(" "), Some(TaskRefusal::Blank { field: BlankField::Comment }));
        assert_eq!(
            comment_problem(&"x".repeat(COMMENT_MAX + 1)),
            Some(TaskRefusal::FieldCap { field: CappedField::Comment, max: COMMENT_MAX, length: COMMENT_MAX + 1 })
        );
    }

    #[test]
    fn length_is_counted_in_characters_as_kept() {
        // An emoji is one character, not two UTF-16 units.
        assert_eq!(title_problem(&"👍".repeat(TITLE_MAX)), None);
        // Spaces at a title's ends are not kept, so they do not count.
        assert_eq!(title_problem(&format!("  {}  ", "x".repeat(TITLE_MAX))), None);
        assert_eq!(comment_problem(&format!("  {}  ", "x".repeat(COMMENT_MAX))), None);
        // A brief is kept as written: its spaces count.
        assert_eq!(kept_length(CappedField::Body, "  x  "), 5);
    }

    #[test]
    fn a_measure_tells_the_kept_length_the_cap_and_the_refusal_to_come() {
        assert_eq!(measure(CappedField::Title, " Fix it \n"), Measure { kept: 6, cap: TITLE_MAX, problem: None });
        assert_eq!(measure(CappedField::Comment, "  "), Measure { kept: 0, cap: COMMENT_MAX, problem: Some(TaskRefusal::Blank { field: BlankField::Comment }) });
        let long = measure(CappedField::Body, &"x".repeat(BODY_MAX + 2));
        assert_eq!((long.kept, long.cap), (BODY_MAX + 2, BODY_MAX));
        assert!(matches!(long.problem, Some(TaskRefusal::FieldCap { .. })));
    }

    #[test]
    fn a_label_measure_tells_the_label_kept_and_the_refusal_to_come() {
        assert_eq!(measure_label("  Copy Edit "), LabelMeasure { kept: "copy-edit".into(), problem: None });
        assert_eq!(measure_label(" - "), LabelMeasure { kept: String::new(), problem: Some(TaskRefusal::BadLabel { label: String::new(), max: LABEL_MAX }) });
        assert_eq!(measure_label("a/b").problem, Some(TaskRefusal::BadLabel { label: "a/b".into(), max: LABEL_MAX }), "judged as the change judges it");
    }

    #[test]
    fn a_label_is_kept_trimmed_lowercased_dashed_each_once_and_sorted() {
        assert_eq!(kept(&["  Copy Edit ", "ui", "UI", "big__deal", "-dash-"]), ["big-deal", "copy-edit", "dash", "ui"]);
        assert_eq!(kept(&["Дизайн", "v2"]), ["v2", "дизайн"]);
        assert_eq!(normalize_label("a - _ b"), "a-b");
    }

    #[test]
    fn a_label_in_any_script_is_one_spelling_its_marks_kept_counted_in_characters() {
        assert_eq!(kept(&["cafe\u{301}", "２０２６"]), ["2026", "café"]);
        assert_eq!(kept(&["café", "cafe\u{301}"]), ["café"]);
        assert_eq!(kept(&["हिन्दी", "עִברית", "İş"]).len(), 3);
        assert_eq!(kept(&["می\u{200c}خواهم", "क\u{94d}\u{200d}ष"]).len(), 2);
        assert!(labels(&[&"𠀀".repeat(LABEL_MAX)]).is_ok(), "an ideograph beyond the basic plane is one character");
        assert!(matches!(labels(&["\u{301}a"]), Err(TaskRefusal::BadLabel { .. })), "a mark is no word's start");
    }

    #[test]
    fn labels_sort_as_the_page_sorts_them() {
        // By UTF-16 units: U+20000 is D840 DC00, before U+FA0E — both
        // ideographs no composition changes.
        assert_eq!(kept(&["\u{fa0e}", "\u{20000}"]), ["\u{20000}", "\u{fa0e}"]);
    }

    #[test]
    fn a_label_that_is_not_a_word_or_too_long_is_refused_by_name() {
        assert_eq!(labels(&["ok", "a/b"]), Err(TaskRefusal::BadLabel { label: "a/b".into(), max: LABEL_MAX }));
        assert_eq!(labels(&["   "]), Err(TaskRefusal::BadLabel { label: String::new(), max: LABEL_MAX }));
        let long = "x".repeat(LABEL_MAX + 1);
        assert_eq!(labels(&[&long]), Err(TaskRefusal::BadLabel { label: long.clone(), max: LABEL_MAX }));
        assert!(labels(&[&"x".repeat(LABEL_MAX)]).is_ok());
        assert!(matches!(labels(&["a b/c"]), Err(TaskRefusal::BadLabel { .. })));
    }

    #[test]
    fn more_labels_than_the_cap_are_refused_counted_after_repeats_fold() {
        assert!(labels(&["a", "b", "c", "d", "e", "A"]).is_ok());
        assert_eq!(labels(&["a", "b", "c", "d", "e", "f"]), Err(TaskRefusal::TooManyLabels { max: LABELS_MAX }));
    }
}
