//! Each rule names the line of string-width 8.3.0's `index.js` (SW) it
//! follows.

use super::{clusters, eaw, ink_width, is_default_ignorable, joins, sets};

fn width(cluster: &str) -> usize {
    ink_width(cluster)
}

#[test]
fn invisible_cluster_measures_zero() {
    // SW:20, 49-53, 177-180.
    for cluster in ["\u{200B}", "\u{301}", "\u{600}"] {
        assert_eq!(width(cluster), 0, "{cluster:?}");
    }
}

#[test]
fn width_counts_from_the_first_visible_code_point() {
    // SW:194-199.
    assert_eq!(width("\u{600}1"), 1);
}

#[test]
fn keycap_with_and_without_vs16_is_two() {
    // SW:27.
    assert_eq!(width("1\u{FE0F}\u{20E3}"), 2);
    assert_eq!(width("1\u{20E3}"), 2);
    assert_eq!(width("1\u{FE0F}"), 1);
    assert_eq!(width("a\u{FE0F}\u{20E3}"), 1);
}

#[test]
fn presentation_selector_on_an_rgi_base_is_two() {
    // SW:24.
    assert_eq!(width("❤\u{FE0F}"), 2);
    assert_eq!(width("❤"), 1);
    assert_eq!(width("a\u{FE0F}"), 1);
    assert_eq!(width("⌚\u{FE0E}"), 2);
}

#[test]
fn modifier_on_an_rgi_base_is_two() {
    // SW:24.
    assert_eq!(width("☝\u{1F3FD}"), 2);
    assert_eq!(width("a\u{1F3FD}"), 1);
}

#[test]
fn valid_flag_is_two_invalid_pair_is_one() {
    // SW:24.
    assert_eq!(width("🇺🇦"), 2);
    assert_eq!(width("🇦🇦"), 1);
}

#[test]
fn zwj_sequence_needs_two_pictographs() {
    // SW:30-47.
    assert_eq!(width("❤\u{FE0F}\u{200D}🔥"), 2);
    assert_eq!(width("❤\u{FE0F}\u{200D}"), 1);
}

#[test]
fn zwj_rule_stops_past_fifty_utf16_units() {
    // SW:30-47: at most 50 UTF-16 units.
    let sequence = |links: usize| format!("❤{}", "\u{200D}❤".repeat(links));
    assert_eq!(width(&sequence(24)), 2);
    assert_eq!(width(&sequence(25)), 1);
}

#[test]
fn rgi_single_emoji_are_two() {
    // SW:183-186; the fixture is every single code point V8 matches with
    // `^\p{RGI_Emoji}$`.
    let fixture: serde_json::Value =
        serde_json::from_str(include_str!("../../tests/conformance/rgi_singles.json"))
            .expect("the fixture is JSON");
    let singles = fixture["singles"]
        .as_array()
        .expect("a list of code points");
    assert!(singles.len() > 1000);
    for single in singles {
        let hex = single.as_str().expect("a hex code point");
        let code = u32::from_str_radix(hex, 16).expect("hex");
        let c = char::from_u32(code).expect("a scalar value");
        assert_eq!(width(c.encode_utf8(&mut [0; 4])), 2, "U+{hex}");
    }
}

#[test]
fn hangul_counts_syllable_pieces() {
    // SW:55-123, 188-192.
    for (cluster, expected) in [
        ("\u{1100}", 2),
        ("\u{1100}\u{1161}", 2),
        ("\u{1100}\u{1161}\u{11A8}", 2),
        ("\u{1100}\u{1100}\u{1161}", 4),
        ("\u{1161}", 1),
        ("\u{1100}\u{AC00}", 4),
    ] {
        assert_eq!(width(cluster), expected, "{cluster:?}");
    }
}

#[test]
fn spacing_marks_and_halfwidth_forms_add_their_width() {
    // SW:125-144.
    for (cluster, expected) in [("कि", 2), ("கா", 2), ("कोः", 3), ("ｶﾞ", 2), ("カﾞ", 3)]
    {
        assert_eq!(width(cluster), expected, "{cluster:?}");
    }
}

#[test]
fn conjunct_and_thai_sara_am_count_their_base() {
    assert_eq!(width("क्ष"), 1);
    assert_eq!(width("กำ"), 1);
}

#[test]
fn eaw_matches_get_east_asian_width() {
    // SW:152: Ambiguous is narrow.
    assert_eq!(eaw('\u{17A4}'), 1);
    for c in ['\u{302E}', '\u{302F}', '\u{16FF0}', '\u{16FF1}'] {
        assert_eq!(eaw(c), 2, "{c:?}");
    }
    assert_eq!(eaw('\u{17D8}'), 1);
    assert_eq!(eaw('漢'), 2);
    assert_eq!(eaw('\u{A1}'), 1);
}

#[test]
fn joins_follows_uax29() {
    let mut scratch = String::new();
    let mut joined = |cluster: &str, next: char| joins(&mut scratch, cluster.chars(), next);
    for (cluster, next) in [
        ("e", '\u{301}'),
        ("क्", 'ष'),
        ("🇦", '🇦'),
        ("👨\u{200D}", '👩'),
        ("\u{600}", '1'),
        ("ᄀ", 'ᅡ'),
    ] {
        assert!(joined(cluster, next), "{cluster:?} + {next:?}");
    }
    for (cluster, next) in [("🇦🇦", '🇦'), ("a\u{200D}", '👩'), ("a", '\u{200B}')] {
        assert!(!joined(cluster, next), "{cluster:?} + {next:?}");
    }
}

#[test]
fn lone_default_ignorables_are_v8s() {
    assert!(is_default_ignorable('\u{200B}'));
    assert!(is_default_ignorable('\u{FE0F}'));
    assert!(!is_default_ignorable('\u{301}'));
}

#[test]
fn sets_are_sorted_and_disjoint() {
    for set in [
        sets::INVISIBLE,
        sets::DEFAULT_IGNORABLE,
        sets::SPACING_MARK,
        sets::EXTENDED_PICTOGRAPHIC,
        sets::RGI_PRESENTATION_BASES,
        sets::RGI_MODIFIER_BASES,
    ] {
        assert!(set.iter().all(|&(start, end)| start <= end));
        assert!(set.windows(2).all(|pair| pair[0].1 < pair[1].0));
    }
    assert!(sets::RGI_FLAGS.windows(2).all(|pair| pair[0] < pair[1]));
}

#[test]
fn unicode_versions_are_the_ones_checked() {
    assert_eq!(unicode_width::UNICODE_VERSION, (18, 0, 0));
    assert_eq!(unicode_segmentation::UNICODE_VERSION, (17, 0, 0));
    assert_eq!(sets::UNICODE, "16.0");
}

#[test]
fn text_is_laid_as_its_clusters_each_as_wide_as_the_screen_gives_it() {
    let laid: Vec<(&str, usize)> = clusters("a日e\u{301}👍🏽", 80).collect();
    assert_eq!(laid, [("a", 1), ("日", 2), ("e\u{301}", 1), ("👍🏽", 2)]);
    // No cluster takes more than the row, nor less than a column.
    let narrow: Vec<(&str, usize)> = clusters("日\u{200B}", 1).collect();
    assert_eq!(narrow, [("日", 1), ("\u{200B}", 1)]);
}
