//! An agent's terminal as the benches feed it: agent-like output with SGR,
//! made by a seeded generator (the same for a seed on every run), the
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

/// One line of an agent's output for a terminal of `cols`: words up to a
/// random width, about one in four styled, some lines led by a dim marker.
fn line(rng: &mut Lcg, cols: u16, out: &mut String) {
    let width = rng.int(16, cols as usize - 2);
    let mut taken = 0;
    if rng.int(0, 3) == 0 {
        out.push_str("\x1b[90m•\x1b[0m ");
        taken += 2;
    }
    loop {
        let word = rng.pick(WORDS);
        if taken + word.len() + 1 > width {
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
        taken += word.len() + 1;
    }
    out.push_str("\r\n");
}

/// At least `bytes` of agent-like output from `seed`, in lines written for
/// a terminal of `grid`'s width.
pub fn stream(seed: u64, bytes: usize, grid: Grid) -> Vec<u8> {
    let mut rng = Lcg(seed);
    let mut out = String::with_capacity(bytes + 256);
    while out.len() < bytes {
        line(&mut rng, grid.cols, &mut out);
    }
    out.into_bytes()
}

/// The colours the terminals are drawn in.
pub fn theme() -> TerminalTheme {
    let rgb = |r, g, b| Rgba { r, g, b, a: 255 };
    TerminalTheme {
        foreground: rgb(212, 212, 216),
        background: rgb(18, 18, 20),
        cursor: rgb(236, 236, 239),
        cursor_text: rgb(18, 18, 20),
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
