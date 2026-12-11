//! How text reads on the colour it is drawn on: the least contrast it
//! keeps against it, and how a colour too close moves until it reads.

#[cfg(test)]
mod tests;

use crate::domain::theme::Rgba;

/// The least contrast ratio text keeps against what it is drawn on:
/// WCAG's 4.5:1 for text of a normal size.
const LEAST: f32 = 4.5;

const WHITE: Rgba = Rgba {
    r: 255,
    g: 255,
    b: 255,
    a: 255,
};
const BLACK: Rgba = Rgba {
    r: 0,
    g: 0,
    b: 0,
    a: 255,
};

/// `text` as it is drawn on `ground`, an opaque colour, so that it reads:
/// itself when, laid on `ground` (a faint colour shows it through), it
/// stands at least [`LEAST`] apart from it; else that colour moved straight
/// toward white or black, whichever stands farther from `ground`, by the
/// fewest hundredths of the way that reach it — opaque.
pub(super) fn readable(text: Rgba, ground: Rgba) -> Rgba {
    let shown = mix(ground, text, u32::from(text.a), 255);
    if reads(shown, ground) {
        return text;
    }
    let pole = if contrast(WHITE, ground) > contrast(BLACK, ground) {
        WHITE
    } else {
        BLACK
    };
    (1..=100)
        .map(|hundredths| mix(shown, pole, hundredths, 100))
        .find(|&moved| reads(moved, ground))
        .unwrap_or(pole)
}

/// Whether `text` reads on `ground`: they stand at least [`LEAST`] apart.
fn reads(text: Rgba, ground: Rgba) -> bool {
    contrast(text, ground) >= LEAST
}

/// How far apart two colours stand, by WCAG: the lighter's relative
/// luminance and 0.05 over the darker's and 0.05 — from 1, one colour, to
/// 21, black and white.
fn contrast(a: Rgba, b: Rgba) -> f32 {
    let (a, b) = (luminance(a) + 0.05, luminance(b) + 0.05);
    a.max(b) / a.min(b)
}

/// A colour's relative luminance, by WCAG: its sRGB channels made linear,
/// each weighed by how bright the eye sees it.
fn luminance(color: Rgba) -> f32 {
    let linear = |channel: u8| {
        let c = f32::from(channel) / 255.0;
        if c <= 0.03928 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b)
}

/// `from` moved `part` of `whole` of the way to `to`, channel by channel,
/// rounded — opaque.
fn mix(from: Rgba, to: Rgba, part: u32, whole: u32) -> Rgba {
    let channel = |from: u8, to: u8| {
        let sum = u32::from(from) * (whole - part) + u32::from(to) * part;
        u8::try_from((sum + whole / 2) / whole).unwrap_or(u8::MAX)
    };
    Rgba {
        r: channel(from.r, to.r),
        g: channel(from.g, to.g),
        b: channel(from.b, to.b),
        a: 255,
    }
}
