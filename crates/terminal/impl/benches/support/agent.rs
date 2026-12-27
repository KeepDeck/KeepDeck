//! An agent's terminal as the benches feed it: agent-like output with SGR,
//! made by a seeded generator (the same for a seed on every run) whole or a
//! line at a time — plain, or mixed with lines wider than the terminal and
//! Unicode — the
//! colours it is drawn in, and a PTY and a clipboard that drop everything.
//! Bench tooling that makes the input, shared by this crate's benches as
//! its tests share `tests/support`; keepdeck-vt's benches keep their own:
//! benches of two crates share code only through a crate or an API made for
//! them, and a few lines that make test input earn neither.

use keepdeck_terminal::domain::clipboard::{Clipboard, Reply};
use keepdeck_terminal::domain::terminal::{Grid, PtyWriter};
use keepdeck_terminal::domain::theme::{Rgba, TerminalTheme};

/// A seeded linear congruential generator (Knuth's MMIX constants).
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.0 >> 33
    }

    /// In `low..=high`.
    fn int(&mut self, low: usize, high: usize) -> usize {
        low + (self.next() % (high - low + 1) as u64) as usize
    }

    fn pick<'a>(&mut self, items: &[&'a str]) -> &'a str {
        items[self.int(0, items.len() - 1)]
    }
}

const WORDS: &[&str] = &[
    "the",
    "a",
    "to",
    "of",
    "and",
    "is",
    "for",
    "file",
    "test",
    "src",
    "fn",
    "let",
    "impl",
    "match",
    "Ok",
    "Err",
    "Some",
    "None",
    "cargo",
    "build",
    "passed",
    "failed",
    "Reading",
    "Editing",
    "Bash",
    "Grep",
    "tokens",
    "agent",
    "pane",
    "terminal",
    "render",
    "row",
    "src/app/ptyManager.ts",
    "crates/terminal/impl/src/lib.rs",
    "=>",
    "::",
    "{}",
    "42",
    "1024",
];

/// What a word may be drawn in: the basic colours, bold and dim, the
/// 256-colour and the truecolor forms.
const STYLES: &[&str] = &[
    "\x1b[31m",
    "\x1b[32m",
    "\x1b[33m",
    "\x1b[36m",
    "\x1b[1m",
    "\x1b[2m",
    "\x1b[38;5;208m",
    "\x1b[38;2;120;160;240m",
];

/// What a mixed line may hold beside the words: wide CJK, emoji, a
/// combining mark, accented and non-Latin letters, a symbol.
const UNICODE: &[&str] = &[
    "日本語",
    "テスト",
    "端末",
    "🙂",
    "🚀",
    "e\u{301}",
    "naïve",
    "Ελληνικά",
    "кириллица",
    "✓",
];

/// Words up to `width` cells after `taken`, about one in four styled; with
/// `unicode`, about one in three from [`UNICODE`]. Plain, it draws from the
/// generator exactly as it always did.
fn words(rng: &mut Lcg, width: usize, mut taken: usize, unicode: bool, out: &mut String) {
    loop {
        let word = if unicode && rng.int(0, 2) == 0 {
            rng.pick(UNICODE)
        } else {
            rng.pick(WORDS)
        };
        let cells = word.chars().count();
        if taken + cells + 1 > width {
            break;
        }
        if rng.int(0, 3) == 0 {
            out.push_str(rng.pick(STYLES));
            out.push_str(word);
            out.push_str("\x1b[0m");
        } else {
            out.push_str(word);
        }
        out.push(' ');
        taken += cells + 1;
    }
    out.push_str("\r\n");
}

/// One line of an agent's output for a terminal of `cols`: words up to a
/// random width, about one in four styled, some lines led by a dim marker.
fn line(rng: &mut Lcg, cols: u16, out: &mut String) {
    let width = rng.int(16, cols as usize - 2);
    let mut taken = 0;
    if rng.int(0, 3) == 0 {
        out.push_str("\x1b[90m•\x1b[0m ");
        taken += 2;
    }
    words(rng, width, taken, false, out);
}

/// Agent-like output from a seed, made a line at a time, so a long stream
/// is never held whole.
pub struct Output {
    rng: Lcg,
    cols: u16,
    mixed: bool,
}

impl Output {
    /// Lines for a terminal of `grid`'s width; `mixed`,
    /// among them about one in ten two to four rows wide, wrapped by the
    /// terminal, and one in ten with Unicode.
    pub fn new(seed: u64, grid: Grid, mixed: bool) -> Self {
        Self {
            rng: Lcg(seed),
            cols: grid.cols,
            mixed,
        }
    }

    /// At least `bytes` more of the output, in whole lines, and how many
    /// lines.
    pub fn take(&mut self, bytes: usize) -> (Vec<u8>, usize) {
        let mut out = String::with_capacity(bytes + 256);
        let mut lines = 0;
        while out.len() < bytes {
            self.line(&mut out);
            lines += 1;
        }
        (out.into_bytes(), lines)
    }

    /// The next line, appended to `out`.
    fn line(&mut self, out: &mut String) {
        let cols = self.cols as usize;
        if self.mixed {
            match self.rng.int(0, 9) {
                0 => {
                    let width = self.rng.int(2 * cols, 4 * cols);
                    return words(&mut self.rng, width, 0, false, out);
                }
                1 => {
                    let width = self.rng.int(16, cols - 2);
                    return words(&mut self.rng, width, 0, true, out);
                }
                _ => {}
            }
        }
        line(&mut self.rng, self.cols, out);
    }
}


/// The colours the terminals are drawn in.
pub fn theme() -> TerminalTheme {
    let rgb = |r, g, b| Rgba { r, g, b, a: 255 };
    TerminalTheme {
        foreground: rgb(212, 212, 216),
        background: rgb(18, 18, 20),
        cursor: rgb(236, 236, 239),
        selection: rgb(114, 165, 243),
        found: rgb(255, 254, 61),
        found_current: rgb(238, 146, 59),
        scrollbar: rgb(255, 255, 255),
        ansi: std::array::from_fn(|i| {
            let i = 15 * i as u8;
            rgb(i, 255 - i, i / 2)
        }),
    }
}

/// The PTY each terminal writes to, and the clipboard: they drop
/// everything.
pub struct Discard;

impl PtyWriter for Discard {
    fn write(&self, _: Vec<u8>) {}

    fn resize(&self, _: Grid) {}
}

impl Clipboard for Discard {
    fn write(&self, _: String) {}

    fn text(&self, _: Reply) {}

    fn image_file(&self, _: Reply) {}
}
