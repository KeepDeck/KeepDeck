//! keepdeck-vt's speed on the output a pane sees: plain lines into a full
//! history, coloured compiler output, an Ink app's synchronized redraws,
//! wide text and clusters, and a reflow of a long history. The inputs are
//! made here, the same on every run; only the public API is used.

use std::hint::black_box;

use criterion::{criterion_group, criterion_main, Criterion, Throughput};
use keepdeck_vt::{Palette, Setup, VtEmulator};

const MIB: usize = 1 << 20;

fn emulator(cols: usize, rows: usize, scrollback: usize) -> VtEmulator {
    VtEmulator::new(Setup {
        cols,
        rows,
        scrollback,
        palette: Palette {
            foreground: [0xd4, 0xd4, 0xd4],
            background: [0x1e, 0x1e, 0x1e],
            cursor: [0xff, 0xff, 0xff],
            ansi: [[0x80; 3]; 16],
        },
        new_line_mode: false,
        cursor_blink: true,
    })
}

/// Feeds all of `bytes`: `process` stops where a synchronized update
/// opens or closes.
fn feed(em: &mut VtEmulator, mut bytes: &[u8]) {
    while !bytes.is_empty() {
        let read = em.process(bytes).unwrap_or(bytes.len());
        bytes = &bytes[read..];
    }
    black_box(em.take_changes());
}

/// Lines of `line(i)` until `size` bytes.
fn lines(size: usize, line: impl Fn(usize) -> String) -> Vec<u8> {
    let mut out = Vec::with_capacity(size + 256);
    let mut i = 0;
    while out.len() < size {
        out.extend_from_slice(line(i).as_bytes());
        i += 1;
    }
    out
}

/// 80 printable ASCII columns and a CRLF.
fn ascii_line(i: usize) -> String {
    let text: String = (0..80)
        .map(|col| char::from(b' ' + ((i + col) % 94) as u8 + 1))
        .collect();
    format!("{text}\r\n")
}

fn flat_ascii_full_history(c: &mut Criterion) {
    let input = lines(16 * MIB, ascii_line);
    let mut em = emulator(120, 40, 10_000);
    feed(&mut em, &lines(11_000 * 82, ascii_line));
    let mut group = c.benchmark_group("vt");
    group.sample_size(10);
    group.throughput(Throughput::Bytes(input.len() as u64));
    group.bench_function("flat_ascii_full_history", |b| {
        b.iter(|| feed(&mut em, &input))
    });
    group.finish();
}

fn sgr_heavy(c: &mut Criterion) {
    let input = lines(4 * MIB, |i| {
        let colour = 31 + i % 7;
        format!(
            "\x1b[1m\x1b[{colour}merror[E0{:03}]\x1b[0m\x1b[1m: mismatched types\x1b[0m\r\n  \x1b[1m\x1b[34m-->\x1b[0m src/module_{}.rs:{}:{}\r\n   \x1b[1m\x1b[34m|\x1b[0m \x1b[38;5;{}mlet\x1b[0m value: \x1b[38;2;{};{};{}mu32\x1b[0m = \x1b[4mcompute\x1b[24m(input);\r\n",
            i % 1000,
            i % 50,
            i % 400,
            i % 80,
            i % 256,
            i % 256,
            (i * 7) % 256,
            (i * 13) % 256,
        )
    });
    let mut em = emulator(120, 40, 10_000);
    let mut group = c.benchmark_group("vt");
    group.sample_size(10);
    group.throughput(Throughput::Bytes(input.len() as u64));
    group.bench_function("sgr_heavy", |b| b.iter(|| feed(&mut em, &input)));
    group.finish();
}

fn ink_redraw(c: &mut Criterion) {
    let input = lines(4 * MIB, |frame| {
        let mut out = String::from("\x1b[?2026h");
        for row in 1..=40 {
            out.push_str(&format!(
                "\x1b[{row};1H\x1b[2K\x1b[3{}m●\x1b[39m frame {frame} row {row}: {}",
                row % 8,
                "─".repeat((frame + row) % 60)
            ));
        }
        out.push_str("\x1b[?2026l");
        out
    });
    let mut em = emulator(120, 40, 10_000);
    let mut group = c.benchmark_group("vt");
    group.sample_size(10);
    group.throughput(Throughput::Bytes(input.len() as u64));
    group.bench_function("ink_redraw", |b| b.iter(|| feed(&mut em, &input)));
    group.finish();
}

fn cjk_emoji(c: &mut Criterion) {
    const PARTS: [&str; 8] = [
        "漢字かな交じり文",
        "👍🏽",
        "👨‍👩‍👧",
        "e\u{301}",
        "한국어 텍스트",
        "🇺🇦",
        "plain ascii ",
        "❤️",
    ];
    let input = lines(4 * MIB, |i| {
        let mut out = String::new();
        for k in 0..6 {
            out.push_str(PARTS[(i + k) % PARTS.len()]);
            out.push(' ');
        }
        out.push_str("\r\n");
        out
    });
    let mut em = emulator(120, 40, 10_000);
    let mut group = c.benchmark_group("vt");
    group.sample_size(10);
    group.throughput(Throughput::Bytes(input.len() as u64));
    group.bench_function("cjk_emoji", |b| b.iter(|| feed(&mut em, &input)));
    group.finish();
}

/// Two reflows an iteration: 10 000 lines of 100 characters narrowed from
/// 120 columns to 80, then widened back.
fn reflow_10k(c: &mut Criterion) {
    let mut em = emulator(120, 40, 10_000);
    feed(
        &mut em,
        &lines(10_040 * 102, |i| {
            let text: String = (0..100)
                .map(|col| char::from(b'a' + ((i + col) % 26) as u8))
                .collect();
            format!("{text}\r\n")
        }),
    );
    let mut group = c.benchmark_group("vt");
    group.sample_size(10);
    group.bench_function("reflow_10k", |b| {
        b.iter(|| {
            em.resize(80, 40);
            em.resize(120, 40);
            black_box(em.take_changes());
        })
    });
    group.finish();
}

criterion_group!(
    benches,
    flat_ascii_full_history,
    sgr_heavy,
    ink_redraw,
    cjk_emoji,
    reflow_10k
);
criterion_main!(benches);
