//! Characters the painter draws as rectangles rather than glyphs, and symbols
//! the face lacks drawn as ones it has.
//!
//! `mono_symbol_substitute` is from ClaudeWrapper term_gpu panel_render.rs at
//! b44ab96d (Apache-2.0), verbatim. `block_rects` is written here from the
//! Unicode code chart for Block Elements (U+2580–U+259F).

use super::instances::RectInstance;

/// A part of a cell in eighths of it: left, top, right, bottom.
type Eighths = [u8; 4];

/// The four quadrants, as bits of the masks below.
const QUADRANTS: [(u8, Eighths); 4] = [
    (0b0001, [0, 0, 4, 4]), // upper left
    (0b0010, [4, 0, 8, 4]), // upper right
    (0b0100, [0, 4, 4, 8]), // lower left
    (0b1000, [4, 4, 8, 8]), // lower right
];

/// U+2596 ▖ to U+259F ▟, in chart order: the quadrants each covers.
const QUADRANT_BLOCKS: [u8; 10] = [
    0b0100, // ▖ lower left
    0b1000, // ▗ lower right
    0b0001, // ▘ upper left
    0b1101, // ▙ upper left, lower left, lower right
    0b1001, // ▚ upper left, lower right
    0b0111, // ▛ upper left, upper right, lower left
    0b1011, // ▜ upper left, upper right, lower right
    0b0010, // ▝ upper right
    0b0110, // ▞ upper right, lower left
    0b1110, // ▟ upper right, lower left, lower right
];

/// Draw a block element (U+2580–U+259F) or the pause symbol (U+23F8) as
/// rectangles over the cell at `x, y` of `w × h` physical px, edges on whole
/// pixels, so neighbouring cells tile without the seams an anti-aliased glyph
/// leaves. Returns `false`, pushing nothing, for any other character: it is a
/// glyph's.
pub(super) fn block_rects(
    ch: char,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    color: [f32; 4],
    out: &mut Vec<RectInstance>,
) -> bool {
    let mut part = |[left, top, right, bottom]: Eighths, color: [f32; 4]| {
        let edge = |origin: f32, size: f32, eighths: u8| {
            (origin + size * f32::from(eighths) / 8.0).round()
        };
        let (x0, x1) = (edge(x, w, left), edge(x, w, right));
        let (y0, y1) = (edge(y, h, top), edge(y, h, bottom));
        out.push(RectInstance {
            pos: [x0, y0],
            size: [x1 - x0, y1 - y0],
            color,
        });
    };
    match u32::from(ch) {
        // ▀ upper half
        0x2580 => part([0, 0, 8, 4], color),
        // ▁ lower one eighth … █ full block: the lower n eighths
        n @ 0x2581..=0x2588 => part([0, 8 - (n - 0x2580) as u8, 8, 8], color),
        // ▉ left seven eighths … ▏ left one eighth
        n @ 0x2589..=0x258F => part([0, 0, (0x2590 - n) as u8, 8], color),
        // ▐ right half
        0x2590 => part([4, 0, 8, 8], color),
        // ░ light, ▒ medium, ▓ dark shade: the cell at a quarter, half, three
        // quarters of the colour
        n @ 0x2591..=0x2593 => {
            let [r, g, b, a] = color;
            part([0, 0, 8, 8], [r, g, b, a * (n - 0x2590) as f32 / 4.0]);
        }
        // ▔ upper one eighth
        0x2594 => part([0, 0, 8, 1], color),
        // ▕ right one eighth
        0x2595 => part([7, 0, 8, 8], color),
        n @ 0x2596..=0x259F => {
            let mask = QUADRANT_BLOCKS[(n - 0x2596) as usize];
            for (bit, quadrant) in QUADRANTS {
                if mask & bit != 0 {
                    part(quadrant, color);
                }
            }
        }
        // ⏸ double vertical bar: two equal bars, a bar's width apart, centred
        // in the cell
        0x23F8 => {
            let bar = (w / 5.0).round().max(1.0);
            let left = x + ((w - 3.0 * bar) / 2.0).round();
            let top = y + (h / 4.0).round();
            let height = y + (h * 3.0 / 4.0).round() - top;
            for bar_left in [left, left + 2.0 * bar] {
                out.push(RectInstance {
                    pos: [bar_left, top],
                    size: [bar, height],
                    color,
                });
            }
        }
        _ => return false,
    }
    true
}

/// Remap a symbol codepoint the system monospace font lacks to a visually
/// equivalent one it has, so it rasterizes as a tinted monochrome glyph instead
/// of falling through to the colour-emoji font (a boxed bitmap).
///
/// `U+23FA` (⏺, Claude Code's bullet) → `U+25CF` (●): macOS's default monospace
/// (Menlo) has ● but not ⏺ — and no installed monochrome font has ⏺, so it would
/// otherwise resolve to Apple Color Emoji and paint a boxed colour bitmap that
/// ignores the SGR text colour. ● is the same filled circle, renders monochrome
/// (tinted to fg), and matches Warp (whose configured font merely happens to
/// cover U+23FA). Only the glyph lookup is remapped; the cell keeps the original
/// char, so selection / copy are unaffected.
///
/// The same problem hits Claude Code's other media-status glyphs (stop /
/// play-pause / rewind / fast-forward). Menlo covers NONE of the U+23xx media
/// codepoints but DOES cover the geometric-shapes block (U+25xx), so each maps
/// to its closest monochrome shape. These targets are outside the block-painter
/// range (U+2580–259F), so they still shape through the font path and tint to fg
/// — unlike the colour-emoji boxes they replace.
///
/// `⏸` (pause, U+23F8) is the exception: no single mono glyph gives its
/// two-bar look, so it is NOT remapped here — it is painted natively as two
/// rects in `block_rects`.
pub(super) fn mono_symbol_substitute(ch: char) -> char {
    match ch {
        '\u{23FA}' => '\u{25CF}', // ⏺ record       → ● black circle
        '\u{23F9}' => '\u{25A0}', // ⏹ stop         → ■ black square
        '\u{23EF}' => '\u{25B6}', // ⏯ play/pause   → ▶ black right triangle
        '\u{23EA}' => '\u{25C0}', // ⏪ rewind       → ◀ black left triangle
        '\u{23E9}' => '\u{25B6}', // ⏩ fast-forward → ▶ black right triangle
        _ => ch,
    }
}

#[cfg(test)]
mod tests;
