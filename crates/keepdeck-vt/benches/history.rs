//! What packing the history saves, and what it costs a scroll and a search.
//! A pane's history is filled at 120 columns with agent-like output and
//! with the palettes' worst case, a truecolor gradient of one colour a cell,
//! 10 000 and 200 000 lines of each; it prints the bytes the emulator holds
//! before and after every closed block is packed, a 60-row window shown at
//! 1 000 places (unpacked, then packed: cold, then from the cache), a word
//! searched through every line and the whole text built, unpacked and
//! packed. Run once by hand, `cargo bench -p keepdeck-vt --bench history`;
//! no threshold is checked. The streams are made here by a seeded
//! generator, the same on every run; only the public API is used.

use std::alloc::{GlobalAlloc, Layout, System};
use std::hint::black_box;
use std::ops::ControlFlow;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::Instant;

use keepdeck_vt::record::prepare_spill;
use keepdeck_vt::{pack, Finished, LineNo, Palette, Reserve, RowId, Setup, Toward, VtEmulator};

/// The system allocator, counting the bytes allocated and not yet freed.
struct Counting;

static LIVE: AtomicUsize = AtomicUsize::new(0);

// SAFETY: every call goes to the system allocator as it came; the counter
// only adds and takes away the sizes of what it gave and got back.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let at = System.alloc(layout);
        if !at.is_null() {
            LIVE.fetch_add(layout.size(), Relaxed);
        }
        at
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let at = System.alloc_zeroed(layout);
        if !at.is_null() {
            LIVE.fetch_add(layout.size(), Relaxed);
        }
        at
    }

    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        System.dealloc(at, layout);
        LIVE.fetch_sub(layout.size(), Relaxed);
    }

    unsafe fn realloc(&self, at: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        let moved = System.realloc(at, layout, size);
        if !moved.is_null() {
            LIVE.fetch_sub(layout.size(), Relaxed);
            LIVE.fetch_add(size, Relaxed);
        }
        moved
    }
}

#[global_allocator]
static COUNTING: Counting = Counting;

fn live() -> usize {
    LIVE.load(Relaxed)
}

const COLS: usize = 120;
const ROWS: usize = 40;
const WINDOW: usize = 60;
const PLACES: usize = 1000;
const WORD: &str = "ptyManager";
const MIB: f64 = (1 << 20) as f64;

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

    /// In `0.0..1.0`.
    fn unit(&mut self) -> f64 {
        self.next() as f64 / (1u64 << 31) as f64
    }

    /// In `low..=high`.
    fn int(&mut self, low: usize, high: usize) -> usize {
        low + (self.next() % (high - low + 1) as u64) as usize
    }

    fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.int(0, items.len() - 1)]
    }
}

// --- Agent-like output: the plan's prototype generator, re-typed -------------

const WORDS: &[&str] = &[
    "the",
    "a",
    "to",
    "of",
    "and",
    "in",
    "is",
    "for",
    "on",
    "that",
    "with",
    "this",
    "file",
    "test",
    "src",
    "lib",
    "fn",
    "let",
    "mut",
    "pub",
    "impl",
    "struct",
    "enum",
    "match",
    "return",
    "Ok",
    "Err",
    "Some",
    "None",
    "self",
    "async",
    "await",
    "const",
    "import",
    "export",
    "default",
    "function",
    "interface",
    "type",
    "string",
    "number",
    "boolean",
    "undefined",
    "null",
    "error",
    "warning",
    "info",
    "debug",
    "cargo",
    "build",
    "npm",
    "run",
    "vitest",
    "passed",
    "failed",
    "running",
    "Reading",
    "Editing",
    "Writing",
    "Bash",
    "Grep",
    "Glob",
    "TodoWrite",
    "tokens",
    "context",
    "agent",
    "pane",
    "workspace",
    "terminal",
    "scrollback",
    "memory",
    "buffer",
    "line",
    "cell",
    "row",
    "column",
    "render",
    "canvas",
    "src/app/ptyManager.ts",
    "crates/term_core/src/grid.rs",
    "src-tauri/src/session.rs",
    "TerminalPane.tsx",
    "0.35.6",
    "42",
    "1024",
    "10_000",
    "+12",
    "-3",
    "(2",
    "files)",
    "=>",
    "->",
    "::",
    "{}",
    "[]",
    "()",
    ";",
    ",",
    ".",
    ":",
    "Updated",
    "Created",
    "Deleted",
    "Found",
    "matches",
    "lines",
    "ms",
    "s",
    "KB",
    "MB",
];
/// Two columns each.
const WIDE: &[&str] = &[
    "中", "文", "字", "符", "测", "试", "内", "存", "终", "端", "🔥", "🎉", "😀", "📦", "🔍",
];
const TRUECOLORS: &[[u8; 3]] = &[
    [215, 119, 87],
    [177, 185, 249],
    [78, 186, 101],
    [255, 107, 128],
    [153, 153, 153],
    [255, 193, 7],
    [122, 180, 232],
    [235, 159, 127],
    [136, 136, 136],
    [80, 80, 80],
    [196, 167, 231],
    [171, 43, 63],
    [47, 157, 68],
    [102, 102, 102],
    [204, 204, 204],
];
const BG_TRUE: &[[u8; 3]] = &[[34, 92, 43], [122, 41, 54], [55, 55, 55], [40, 40, 60]];
const CLOSES: &[&str] = &["\x1b[0m", "\x1b[m", "\x1b[39;22;49m"];

fn rgb([r, g, b]: [u8; 3]) -> String {
    format!("{r};{g};{b}")
}

/// One styled stretch's opening and closing sequences, or none.
fn sgr(rng: &mut Lcg) -> (String, &'static str) {
    let r = rng.unit();
    let mut parts = Vec::new();
    if r >= 0.70 {
        parts.push(format!("38;2;{}", rgb(*rng.pick(TRUECOLORS))));
    } else if r >= 0.60 {
        parts.push(format!("38;5;{}", rng.int(0, 255)));
    } else if r >= 0.45 {
        let colours: Vec<usize> = (30..38).chain(90..98).collect();
        parts.push(rng.pick(&colours).to_string());
    }
    let a = rng.unit();
    if a < 0.05 {
        parts.insert(0, "1".into());
    } else if a < 0.10 {
        parts.insert(0, "2".into());
    }
    if rng.unit() < 0.03 {
        if rng.unit() < 0.5 {
            parts.push(format!("48;5;{}", rng.int(232, 255)));
        } else {
            parts.push(format!("48;2;{}", rgb(*rng.pick(BG_TRUE))));
        }
    }
    if parts.is_empty() {
        return (String::new(), "");
    }
    (format!("\x1b[{}m", parts.join(";")), *rng.pick(CLOSES))
}

/// A word fitting `budget` cells, a wide character for about one in a
/// hundred.
fn word(rng: &mut Lcg, budget: usize) -> (String, usize) {
    let (mut out, mut cells) = (String::new(), 0);
    for ch in rng.pick(WORDS).chars() {
        if rng.unit() < 0.01 && cells + 2 <= budget {
            out.push_str(rng.pick(WIDE));
            cells += 2;
        } else if cells < budget {
            out.push(ch);
            cells += 1;
        } else {
            break;
        }
    }
    (out, cells)
}

/// Styled text exactly `width` cells wide.
fn text_line(rng: &mut Lcg, width: usize) -> String {
    let (mut out, mut cells) = (String::new(), 0);
    let lead = rng.unit();
    if lead < 0.25 && width >= 6 {
        if rng.unit() < 0.5 {
            out.push_str("\x1b[2m  ⎿  \x1b[22m");
            cells += 5;
        } else {
            out.push_str("    ");
            cells += 4;
        }
    } else if lead < 0.40 && width >= 3 {
        let colour = rgb(*rng.pick(TRUECOLORS));
        out.push_str(&format!("\x1b[38;2;{colour}m●\x1b[39m "));
        cells += 2;
    }
    while cells < width {
        let (open, close) = sgr(rng);
        let (mut stretch, mut taken) = (String::new(), 0);
        for _ in 0..rng.int(1, 6) {
            if cells + taken >= width {
                break;
            }
            let (text, n) = word(rng, width - cells - taken);
            if n == 0 {
                break;
            }
            stretch.push_str(&text);
            taken += n;
            if cells + taken < width {
                stretch.push(' ');
                taken += 1;
            }
        }
        if taken == 0 {
            stretch = ".".repeat(width - cells);
            taken = width - cells;
        }
        out.push_str(&open);
        out.push_str(&stretch);
        out.push_str(close);
        cells += taken;
    }
    out
}

/// A line as an agent CLI prints it: empty, short, long, a rule, or a diff
/// line on a full-width background.
fn agent_line(rng: &mut Lcg, _: usize) -> String {
    let r = rng.unit();
    if r < 0.10 {
        return String::new();
    }
    let width = if r < 0.40 {
        rng.int(1, 40)
    } else if r < 0.78 {
        rng.int(41, 100)
    } else if r < 0.92 {
        rng.int(101, COLS - 1)
    } else {
        COLS
    };
    let kind = rng.unit();
    if width == COLS && kind < 0.30 {
        let colour = rgb(*rng.pick(TRUECOLORS));
        return format!("\x1b[38;2;{colour}m{}\x1b[39m", "─".repeat(COLS));
    }
    if width == COLS && kind < 0.65 {
        let bg = format!("48;2;{}", rgb(*rng.pick(BG_TRUE)));
        let text = rng.int(10, 100.min(COLS - 8));
        let sign = if rng.unit() < 0.5 { '+' } else { '-' };
        let number = format!("{:4} {sign} ", rng.int(1, 9999));
        let body = text_line(rng, text - number.len())
            .replace("\x1b[0m", &format!("\x1b[0;{bg}m"))
            .replace("\x1b[m", &format!("\x1b[0;{bg}m"))
            .replace("\x1b[39;22;49m", &format!("\x1b[39;22;{bg}m"));
        return format!("\x1b[{bg}m{number}{body}{}\x1b[0m", " ".repeat(COLS - text));
    }
    text_line(rng, width)
}

/// A row of full blocks, each in a colour of its own: no two cells of a
/// block's lines share a style.
fn gradient_line(_: &mut Lcg, line: usize) -> String {
    let mut out = String::with_capacity(COLS * 24);
    for col in 0..COLS {
        let (r, g, b) = (col * 2, line % 256, (line / 256 + col) % 256);
        out.push_str(&format!("\x1b[38;2;{r};{g};{b}m█"));
    }
    out.push_str("\x1b[0m");
    out
}

// --- Measuring ----------------------------------------------------------------

fn emulator(scrollback: usize) -> VtEmulator {
    VtEmulator::new(Setup {
        cols: COLS,
        rows: ROWS,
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

/// Feeds `lines` lines of `line`, a chunk at a time; returns the bytes fed.
fn fill(em: &mut VtEmulator, lines: usize, line: fn(&mut Lcg, usize) -> String) -> usize {
    let mut rng = Lcg(0x5eed);
    let (mut chunk, mut fed) = (String::new(), 0);
    for at in 0..lines {
        chunk.push_str(&line(&mut rng, at));
        chunk.push_str("\r\n");
        if chunk.len() >= 1 << 16 || at + 1 == lines {
            let mut rest = chunk.as_bytes();
            while !rest.is_empty() {
                let taken = em.process(rest).unwrap_or(rest.len());
                rest = &rest[taken..];
            }
            fed += chunk.len();
            chunk.clear();
        }
    }
    black_box(em.take_changes());
    fed
}

/// A frame's read of the window at `top`: shown, then its rows laid out.
fn frame(em: &mut VtEmulator, top: RowId) {
    em.show(0, COLS, top, WINDOW);
    let view = em.view();
    let start = view.index_of(top);
    let cells: usize = view
        .rows(start..start + WINDOW)
        .map(|shown| shown.row.cells().len())
        .sum();
    black_box(cells);
}

/// Each place's first and second frame, in µs.
fn windows(em: &mut VtEmulator, places: &[RowId]) -> (Vec<f64>, Vec<f64>) {
    let (mut first, mut second) = (Vec::new(), Vec::new());
    for &top in places {
        for times in [&mut first, &mut second] {
            let at = Instant::now();
            frame(em, top);
            times.push(at.elapsed().as_secs_f64() * 1e6);
        }
    }
    (first, second)
}

/// The `p`th quantile, 0..=1.
fn quantile(times: &mut [f64], p: f64) -> f64 {
    times.sort_by(f64::total_cmp);
    times[((times.len() - 1) as f64 * p).round() as usize]
}

fn p50_p99(mut times: Vec<f64>) -> String {
    format!(
        "p50 {:.1} µs, p99 {:.1} µs",
        quantile(&mut times, 0.5),
        quantile(&mut times, 0.99)
    )
}

/// The best of five runs of `run`, in ms, and what it counted.
fn best(mut run: impl FnMut() -> usize) -> (f64, usize) {
    let (mut fastest, mut counted) = (f64::MAX, 0);
    for _ in 0..5 {
        let at = Instant::now();
        counted = run();
        fastest = fastest.min(at.elapsed().as_secs_f64() * 1e3);
    }
    (fastest, counted)
}

/// How often `WORD` is found in the held lines.
fn search(em: &mut VtEmulator) -> usize {
    let mut hits = 0;
    em.scan(LineNo(0), Toward::Newer, |_, text| {
        hits += text.text().matches(WORD).count();
        ControlFlow::Continue(())
    });
    hits
}

/// The held lines' text, as a copy of them all builds it; its length.
fn text(em: &mut VtEmulator) -> usize {
    let mut out = String::new();
    em.scan(LineNo(0), Toward::Newer, |_, text| {
        if !text.continues() && !out.is_empty() {
            out.push('\n');
        }
        out.push_str(text.text());
        ControlFlow::Continue(())
    });
    black_box(&out);
    out.len()
}

fn run(name: &str, lines: usize, line: fn(&mut Lcg, usize) -> String) {
    let start = live();
    let empty = emulator(lines);
    let screen = live() - start;
    drop(empty);
    let mut em = emulator(lines);
    let fed = fill(&mut em, lines, line);
    let unpacked = live() - start - screen;

    let mut rng = Lcg(0x9e37_79b9);
    let view = em.view();
    let history = view.visible_start();
    let places: Vec<RowId> = (0..PLACES)
        .map(|_| {
            let at = rng.int(0, history - WINDOW);
            view.rows(at..at + 1).next().expect("a held row").id
        })
        .collect();
    let bottom = view
        .rows(history..history + 1)
        .next()
        .expect("the screen")
        .id;

    let (plain, _) = windows(&mut em, &places);
    let (search_plain, hits) = best(|| search(&mut em));
    let (text_plain, length) = best(|| text(&mut em));

    em.show(0, COLS, bottom, ROWS);
    let mut blocks = 0;
    while let Some(job) = em.take_pack_job() {
        em.install_packed(pack(&job));
        blocks += 1;
    }
    let packed = live() - start - screen;

    let (cold, cached) = windows(&mut em, &places);
    let (search_packed, _) = best(|| search(&mut em));
    let (text_packed, _) = best(|| text(&mut em));

    println!(
        "{name}, {lines} lines at {COLS} columns ({:.1} MiB fed):",
        fed as f64 / MIB
    );
    println!(
        "  history {:.2} MiB, packed {:.2} MiB ({:.0}%, {blocks} blocks), {:.1} → {:.1} bytes a line",
        unpacked as f64 / MIB,
        packed as f64 / MIB,
        100.0 * packed as f64 / unpacked as f64,
        unpacked as f64 / lines as f64,
        packed as f64 / lines as f64,
    );
    println!(
        "  a {WINDOW}-row window at {PLACES} places: unpacked {}; packed, cold {}; cached {}",
        p50_p99(plain),
        p50_p99(cold),
        p50_p99(cached)
    );
    println!(
        "  \"{WORD}\" through every line ({hits} hits): unpacked {search_plain:.2} ms, packed {search_packed:.2} ms"
    );
    println!(
        "  the whole text ({:.1} MiB): unpacked {text_plain:.2} ms, packed {text_packed:.2} ms",
        length as f64 / MIB
    );
}

fn spill_line(_: &mut Lcg, at: usize) -> String {
    format!("ROW-{at:07}")
}

fn feed_bytes(em: &mut VtEmulator, mut bytes: &[u8]) {
    while !bytes.is_empty() {
        let read = em.process(bytes).unwrap_or(bytes.len());
        assert!(read > 0, "process reads at least one byte");
        bytes = &bytes[read..];
    }
}

fn feed_reprint(em: &mut VtEmulator, blocks: usize, k: usize) {
    let ranges: &[(usize, usize)] = match k {
        2 => &[(10, 21), (30, 41)],
        4 => &[(10, 21), (30, 41), (50, 61), (70, 81)],
        _ => unreachable!("k is 2 or 4"),
    };
    let mut chunk = String::new();
    for block in 0..blocks {
        let base = block * 256;
        for &(from, to) in ranges {
            for offset in from..to {
                chunk.push_str(&format!("ROW-{:07}\r\n", base + offset));
                if chunk.len() >= 1 << 16 {
                    feed_bytes(em, chunk.as_bytes());
                    chunk.clear();
                }
            }
        }
    }
    feed_bytes(em, chunk.as_bytes());
}

#[derive(Clone, Copy)]
struct SpillResult {
    target: usize,
    n: usize,
    k: usize,
    e: usize,
    p: usize,
    a: usize,
    after: usize,
    accepted: usize,
    plain: usize,
    lines_after: usize,
    fragments: usize,
}

fn measure_spill(target: usize, k: usize, next_id: &mut u64) -> SpillResult {
    let mut em = emulator(usize::MAX);
    let e = live();
    let fed = fill(&mut em, target + ROWS - 1, spill_line);
    let n = em.view().visible_start();
    assert_eq!(n, target, "fed {fed} bytes and reached history {n}");
    while let Some(job) = em.take_pack_job() {
        em.install_packed(pack(&job));
    }
    let p = live();
    let mut accepted = 0;
    loop {
        let reserve = Reserve {
            session: 1,
            generation: 1,
            id: *next_id,
        };
        let Some(job) = em.take_spill_job(reserve, 512) else {
            break;
        };
        *next_id = next_id.checked_add(1).expect("reserve ids stay unique");
        let prepared = prepare_spill(&job).expect("spill data prepares");
        let receipt = prepared.confirm();
        drop(job);
        assert_eq!(
            em.finish_spill(receipt),
            Finished::Accepted,
            "spill block is accepted"
        );
        accepted += 1;
    }
    assert!(accepted > 0, "at least one block is accepted");
    let a = live();
    let plain = n.div_ceil(256) - accepted;

    feed_bytes(&mut em, b"\x1b[2J\x1b[H\x1b[3J");
    feed_reprint(&mut em, accepted, k);
    feed_bytes(&mut em, &[b'\n'; ROWS - 1]);
    em.close_frame();
    let after = live();
    let fragments = accepted * k;
    let lines_after = em.view().visible_start();
    assert_eq!(
        lines_after,
        fragments * 11,
        "ED3 keeps {fragments} expected fragments"
    );

    SpillResult {
        target,
        n,
        k,
        e,
        p,
        a,
        after,
        accepted,
        plain,
        lines_after,
        fragments,
    }
}

fn spill_mode() {
    let mut next_id = 1;
    let mut results = [None; 4];
    let mut slot = 0;
    for target in [100_000, 1_000_000] {
        for k in [2, 4] {
            results[slot] = Some(measure_spill(target, k, &mut next_id));
            slot += 1;
        }
    }
    println!("\nspill mode: 120x40, ROW-{{i:07}}\\r\\n, target+39 lines; live in bytes (* calculated/expected)");
    println!("target\tN\tk\tE\tP\tA\tA-E\tA-P\taccepted\tplain_tail*\tED3_close-E\tlines_after\tfragments*");
    for r in results.into_iter().flatten() {
        let a_minus_p = i64::try_from(r.a).expect("live bytes fit")
            - i64::try_from(r.p).expect("live bytes fit");
        println!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
            r.target,
            r.n,
            r.k,
            r.e,
            r.p,
            r.a,
            r.a - r.e,
            a_minus_p,
            r.accepted,
            r.plain,
            r.after - r.e,
            r.lines_after,
            r.fragments
        );
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|arg| arg == "spill") {
        drop(args);
        spill_mode();
        return;
    }
    // `cargo bench` passes `--bench`; a test run (`cargo test --benches`)
    // does not, and measures nothing.
    if !args.iter().any(|arg| arg == "--bench") {
        return;
    }
    drop(args);
    for lines in [10_000, 200_000] {
        run("agent-like output", lines, agent_line);
        run("truecolor gradient", lines, gradient_line);
    }
}
