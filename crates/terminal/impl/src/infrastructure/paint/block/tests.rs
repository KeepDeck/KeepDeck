//! The first three tests are from ClaudeWrapper term_gpu tests/native_glyph.rs
//! at b44ab96d (Apache-2.0): the same 10×20 cell and assertions, calling
//! `block_rects`.

use super::*;

/// Paint a single char into a 10×20 cell at the origin and return its rects.
fn paint(ch: char) -> (bool, Vec<RectInstance>) {
    let mut rects = Vec::new();
    let handled = block_rects(ch, 0.0, 0.0, 10.0, 20.0, [1.0, 1.0, 1.0, 1.0], &mut rects);
    (handled, rects)
}

#[test]
fn pause_paints_two_vertical_bars() {
    let (handled, rects) = paint('\u{23F8}'); // ⏸
    assert!(handled, "pause must be handled natively, not shaped");
    assert_eq!(rects.len(), 2, "pause is exactly two bars");

    let (a, b) = (&rects[0], &rects[1]);
    // Both bars are taller than they are wide (vertical), same size, same y.
    for bar in [a, b] {
        assert!(bar.size[1] > bar.size[0], "each bar is vertical: {bar:?}");
    }
    assert_eq!(a.size, b.size, "bars are identical in size");
    assert_eq!(a.pos[1], b.pos[1], "bars share the same top edge");

    // The two bars don't overlap and there is a gap between them.
    let (left, right) = if a.pos[0] <= b.pos[0] { (a, b) } else { (b, a) };
    let left_end = left.pos[0] + left.size[0];
    assert!(
        left_end < right.pos[0],
        "a visible gap separates the two bars"
    );

    // The pair stays inside the cell [0,10] × [0,20].
    assert!(left.pos[0] >= 0.0);
    assert!(right.pos[0] + right.size[0] <= 10.0);
    assert!(a.pos[1] >= 0.0 && a.pos[1] + a.size[1] <= 20.0);

    // The pair is roughly horizontally centered in the cell.
    let pair_mid = (left.pos[0] + right.pos[0] + right.size[0]) / 2.0;
    assert!(
        (pair_mid - 5.0).abs() < 0.5,
        "pair centered in cell, mid={pair_mid}"
    );
}

#[test]
fn non_block_char_is_not_handled() {
    // A plain letter must fall through to the font path.
    let (handled, rects) = paint('A');
    assert!(!handled);
    assert!(rects.is_empty());
}

#[test]
fn full_block_fills_the_cell() {
    let (handled, rects) = paint('\u{2588}'); // █
    assert!(handled);
    assert_eq!(rects.len(), 1);
    assert_eq!(rects[0].size, [10.0, 20.0]);
}

#[test]
fn every_block_element_is_drawn_as_rects() {
    for ch in ('\u{2580}'..='\u{259F}').chain(['\u{23F8}']) {
        let (handled, rects) = paint(ch);
        assert!(handled, "{ch} is drawn as rects");
        assert!(!rects.is_empty(), "{ch} draws something");
        for rect in &rects {
            assert!(
                rect.size[0] > 0.0 && rect.size[1] > 0.0,
                "{ch}: an empty rect {rect:?}"
            );
            assert!(
                rect.pos[0] >= 0.0
                    && rect.pos[1] >= 0.0
                    && rect.pos[0] + rect.size[0] <= 10.0
                    && rect.pos[1] + rect.size[1] <= 20.0,
                "{ch}: {rect:?} leaves the cell"
            );
        }
    }
    for ch in ['A', '\u{257F}', '\u{25A0}', '\u{23F9}'] {
        let (handled, rects) = paint(ch);
        assert!(!handled && rects.is_empty(), "{ch} is a glyph's");
    }
}

/// Which pixels of an 8×8 cell `ch` covers, top row first, `#` covered.
fn coverage(ch: char) -> [String; 8] {
    let mut rects = Vec::new();
    assert!(block_rects(ch, 0.0, 0.0, 8.0, 8.0, [1.0; 4], &mut rects));
    std::array::from_fn(|y| {
        (0..8)
            .map(|x| {
                let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
                let covered = rects.iter().any(|r| {
                    (r.pos[0]..r.pos[0] + r.size[0]).contains(&x)
                        && (r.pos[1]..r.pos[1] + r.size[1]).contains(&y)
                });
                if covered {
                    '#'
                } else {
                    '.'
                }
            })
            .collect()
    })
}

#[test]
fn each_block_element_covers_its_part_of_the_cell_by_the_chart() {
    let half_top = ["########"; 4].into_iter().chain(["........"; 4]);
    assert!(coverage('▀').iter().map(String::as_str).eq(half_top));
    assert_eq!(coverage('▁')[6], "........");
    assert_eq!(coverage('▁')[7], "########");
    assert_eq!(coverage('▃')[4], "........");
    assert_eq!(coverage('▃')[5], "########");
    assert_eq!(coverage('▄')[3], "........");
    assert_eq!(coverage('▄')[4], "########");
    assert_eq!(coverage('▇')[0], "........");
    assert_eq!(coverage('▇')[1], "########");
    assert_eq!(coverage('▉')[0], "#######.");
    assert_eq!(coverage('▌')[7], "####....");
    assert_eq!(coverage('▏')[3], "#.......");
    assert_eq!(coverage('▐')[0], "....####");
    assert_eq!(coverage('▔')[0], "########");
    assert_eq!(coverage('▔')[1], "........");
    assert_eq!(coverage('▕')[5], ".......#");

    let quadrants = |upper: &str, lower: &str| {
        let mut rows = [upper.to_string(), lower.to_string()]
            .into_iter()
            .flat_map(|row| std::iter::repeat_n(row, 4));
        std::array::from_fn::<String, 8, _>(|_| rows.next().unwrap())
    };
    assert_eq!(coverage('▖'), quadrants("........", "####...."));
    assert_eq!(coverage('▗'), quadrants("........", "....####"));
    assert_eq!(coverage('▘'), quadrants("####....", "........"));
    assert_eq!(coverage('▙'), quadrants("####....", "########"));
    assert_eq!(coverage('▚'), quadrants("####....", "....####"));
    assert_eq!(coverage('▛'), quadrants("########", "####...."));
    assert_eq!(coverage('▜'), quadrants("########", "....####"));
    assert_eq!(coverage('▝'), quadrants("....####", "........"));
    assert_eq!(coverage('▞'), quadrants("....####", "####...."));
    assert_eq!(coverage('▟'), quadrants("....####", "########"));
}

#[test]
fn a_shade_is_the_whole_cell_at_a_quarter_half_or_three_quarters() {
    for (ch, alpha) in [('░', 0.25), ('▒', 0.5), ('▓', 0.75)] {
        let mut rects = Vec::new();
        assert!(block_rects(
            ch,
            0.0,
            0.0,
            10.0,
            20.0,
            [0.2, 0.4, 0.6, 0.8],
            &mut rects
        ));
        assert_eq!(rects.len(), 1, "{ch}");
        assert_eq!((rects[0].pos, rects[0].size), ([0.0, 0.0], [10.0, 20.0]));
        assert_eq!(rects[0].color, [0.2, 0.4, 0.6, 0.8 * alpha], "{ch}");
    }
}

#[test]
fn edges_fall_on_whole_pixels() {
    // A 9×19 cell at (18, 38): halves and eighths are fractional.
    let mut rects = Vec::new();
    for ch in ('\u{2580}'..='\u{259F}').chain(['\u{23F8}']) {
        block_rects(ch, 18.0, 38.0, 9.0, 19.0, [1.0; 4], &mut rects);
    }
    for rect in rects {
        for edge in [rect.pos[0], rect.pos[1], rect.size[0], rect.size[1]] {
            assert_eq!(edge, edge.round(), "{rect:?}");
        }
    }
}

#[test]
fn substitutes_the_media_symbols() {
    assert_eq!(mono_symbol_substitute('\u{23FA}'), '\u{25CF}');
    assert_eq!(mono_symbol_substitute('\u{23F9}'), '\u{25A0}');
    assert_eq!(mono_symbol_substitute('\u{23EF}'), '\u{25B6}');
    assert_eq!(mono_symbol_substitute('\u{23EA}'), '\u{25C0}');
    assert_eq!(mono_symbol_substitute('\u{23E9}'), '\u{25B6}');
    assert_eq!(mono_symbol_substitute('A'), 'A');
}
