//! Where a grapheme cluster ends and how many columns it takes, as Ink counts
//! them: an extended grapheme cluster (UAX #29, through `unicode-segmentation`),
//! as wide as string-width 8.3.0 measures it (Ink 8.0.0 measures with it), over
//! the properties of the V8 Ink runs on (`sets`, generated) and East Asian
//! Width from `unicode-width`.

mod sets;

#[cfg(test)]
mod tests;

use unicode_segmentation::{GraphemeCursor, UnicodeSegmentation};
use unicode_width::UnicodeWidthChar;

const ZWJ: char = '\u{200D}';
const VS16: char = '\u{FE0F}';
const KEYCAP: char = '\u{20E3}';
const SKIN_TONES: (char, char) = ('\u{1F3FB}', '\u{1F3FF}');
/// The most code points one cell's cluster holds; a further joiner is
/// dropped, so a cluster ends there.
pub(crate) const CLUSTER_CAP: usize = 32;

/// The longest cluster string-width checks for a ZWJ sequence, in UTF-16 units.
const ZWJ_SEQUENCE_LIMIT: usize = 50;

/// Whether `next` continues the cluster `cluster`: no extended grapheme
/// cluster boundary between them. `text` is scratch space the caller keeps,
/// so the test allocates nothing once it has grown.
pub(crate) fn joins(
    text: &mut String,
    cluster: impl IntoIterator<Item = char>,
    next: char,
) -> bool {
    text.clear();
    text.extend(cluster);
    let at = text.len();
    text.push(next);
    let mut cursor = GraphemeCursor::new(at, text.len(), true);
    // The whole text is given, so no context is ever missing.
    cursor.is_boundary(text, 0) == Ok(false)
}

/// Whether `c` is a default-ignorable code point, which Ink drops when it
/// stands alone.
pub(crate) fn is_default_ignorable(c: char) -> bool {
    holds(sets::DEFAULT_IGNORABLE, c)
}

/// The grapheme clusters of `text`, in order, each with the columns the
/// screen gives it on a row of `cols` ([`span`]): what lays out text the
/// screen does not hold — an input method's composition — cell for cell as
/// the screen would.
pub fn clusters(text: &str, cols: usize) -> impl Iterator<Item = (&str, usize)> {
    text.graphemes(true)
        .map(move |cluster| (cluster, span(cluster, cols)))
}

/// The columns the grapheme cluster `cluster` takes on a row of `cols`: as
/// many as Ink counts, at least one (Ink's grid gives a cluster it counts as
/// zero a column of its own) and at most the row.
pub(crate) fn span(cluster: &str, cols: usize) -> usize {
    ink_width(cluster).clamp(1, cols)
}

/// How many columns string-width 8.3.0 gives the grapheme cluster `cluster`.
pub(crate) fn ink_width(cluster: &str) -> usize {
    // Nothing visible: nothing printed.
    let Some(start) = cluster.find(|c| !holds(sets::INVISIBLE, c)) else {
        return 0;
    };
    if is_emoji(cluster) {
        return 2;
    }
    let visible = &cluster[start..];
    if let Some(width) = hangul(visible) {
        return width;
    }
    let mut chars = visible.chars();
    let first = chars.next().map_or(0, eaw);
    first
        + chars
            .filter(|&c| holds(sets::SPACING_MARK, c) || ('\u{FF00}'..='\u{FFEF}').contains(&c))
            .map(eaw)
            .sum::<usize>()
}

/// East Asian Width as string-width reads it: 2 for Wide and Fullwidth, 1
/// otherwise (Ambiguous is narrow). unicode-width's width, with the five code
/// points where it and get-east-asian-width 1.7.0 disagree corrected.
pub(crate) fn eaw(c: char) -> usize {
    match c {
        '\u{17A4}' => 1,
        '\u{302E}' | '\u{302F}' | '\u{16FF0}' | '\u{16FF1}' => 2,
        _ if c.width() == Some(2) => 2,
        _ => 1,
    }
}

/// The emoji forms string-width counts 2 that East Asian Width does not: an
/// RGI emoji of more than one code point, a keycap, or a ZWJ sequence of at
/// least two pictographs.
fn is_emoji(cluster: &str) -> bool {
    let mut chars = cluster.chars();
    let (Some(a), Some(b)) = (chars.next(), chars.next()) else {
        return false;
    };
    let keycap_base = a.is_ascii_digit() || a == '#' || a == '*';
    let pair = match (chars.next(), chars.next()) {
        (None, _) => true,
        (Some(KEYCAP), None) => return b == VS16 && keycap_base,
        _ => false,
    };
    if pair
        && ((b == KEYCAP && keycap_base)
            || (b == VS16 && holds(sets::RGI_PRESENTATION_BASES, a))
            || ((SKIN_TONES.0..=SKIN_TONES.1).contains(&b) && holds(sets::RGI_MODIFIER_BASES, a))
            || is_flag(a, b))
    {
        return true;
    }
    cluster.contains(ZWJ)
        && cluster.encode_utf16().count() <= ZWJ_SEQUENCE_LIMIT
        && cluster
            .chars()
            .filter(|&c| holds(sets::EXTENDED_PICTOGRAPHIC, c))
            .nth(1)
            .is_some()
}

fn is_flag(a: char, b: char) -> bool {
    sets::RGI_FLAGS
        .binary_search(&(u32::from(a), u32::from(b)))
        .is_ok()
}

/// string-width's Hangul rule over the visible code points from the first
/// one: `None` when that is not a jamo. A leading jamo followed by a vowel
/// jamo (and a trailing one after it) is one syllable of 2; any other jamo
/// counts its own width; the first code point that is no jamo counts with
/// everything after it.
fn hangul(visible: &str) -> Option<usize> {
    let mut points = visible.chars().filter(|&c| !holds(sets::INVISIBLE, c));
    if !points.clone().next().is_some_and(is_jamo) {
        return None;
    }
    let mut width = 0;
    while let Some(c) = points.next() {
        if !is_jamo(c) {
            return Some(width + eaw(c) + points.map(eaw).sum::<usize>());
        }
        if is_leading_jamo(c) && points.clone().next().is_some_and(is_vowel_jamo) {
            points.next();
            if points.clone().next().is_some_and(is_trailing_jamo) {
                points.next();
            }
            width += 2;
            continue;
        }
        width += eaw(c);
    }
    Some(width)
}

fn is_leading_jamo(c: char) -> bool {
    matches!(c, '\u{1100}'..='\u{115F}' | '\u{A960}'..='\u{A97C}')
}

fn is_vowel_jamo(c: char) -> bool {
    matches!(c, '\u{1160}'..='\u{11A7}' | '\u{D7B0}'..='\u{D7C6}')
}

fn is_trailing_jamo(c: char) -> bool {
    matches!(c, '\u{11A8}'..='\u{11FF}' | '\u{D7CB}'..='\u{D7FB}')
}

fn is_jamo(c: char) -> bool {
    is_leading_jamo(c) || is_vowel_jamo(c) || is_trailing_jamo(c)
}

/// Whether one of the sorted, disjoint ranges of `set` holds `c`.
fn holds(set: &[(u32, u32)], c: char) -> bool {
    let c = u32::from(c);
    let after = set.partition_point(|&(start, _)| start <= c);
    after > 0 && set[after - 1].1 >= c
}
