//! The search's rules, on what keepdeck-vt read from real bytes: the
//! needle and its hits, and a view's search driven as the views drive it —
//! every rescan and chunk it asks for read at once.

use std::sync::Arc;

use keepdeck_vt::{pack, LineNo, Toward, VtEmulator};

use super::*;
use crate::domain::screen_for_tests::{emulator, feed, screen};
use crate::domain::selection::{Kind, Unit};

const PLAIN: SearchOptions = SearchOptions {
    match_case: false,
    regex: false,
    whole_word: false,
};

const WORD: SearchOptions = SearchOptions {
    whole_word: true,
    ..PLAIN
};

const REGEX: SearchOptions = SearchOptions {
    regex: true,
    ..PLAIN
};

/// Lines printed one under another.
fn lines(lines: &[&str]) -> Vec<u8> {
    lines.join("\r\n").into_bytes()
}

/// Every hit of `query` on the screen's lines: its line and cells.
fn hits(em: &mut VtEmulator, query: &str, options: SearchOptions) -> Vec<(u64, u32, u32)> {
    let needle = Needle::new(query, options)
        .expect("a query")
        .expect("a needle");
    let all = scan(em, &needle, LineNo(u64::MAX), Toward::Older, Reach::ALL);
    all.hits
        .iter()
        .map(|hit| (hit.line.0, hit.start, hit.end))
        .collect()
}

fn hit(line: u64, start: u32, end: u32) -> Hit {
    Hit {
        line: LineNo(line),
        start,
        end,
    }
}

// --- The needle and its hits ---------------------------------------------------

#[test]
fn a_whole_cyrillic_word_is_not_found_inside_a_longer_one() {
    let mut em = screen(
        40,
        6,
        &lines(&["файлы", "файл_1", "мой файл.", "(файл)", "Файл"]),
    );
    assert_eq!(
        hits(&mut em, "файл", WORD),
        [(2, 4, 8), (3, 1, 5), (4, 0, 4)]
    );
    assert_eq!(hits(&mut em, "файл", PLAIN).len(), 5, "anywhere");
}

#[test]
fn a_whole_word_needs_an_edge_at_its_start_and_at_its_end_and_a_digit_joins() {
    let mut em = screen(
        40,
        6,
        &lines(&["суперфайл", "2файл", "файл1", "xabc", "abc1"]),
    );
    assert_eq!(hits(&mut em, "файл", WORD), [], "a letter or a digit joins");
    assert_eq!(hits(&mut em, "abc", WORD), []);
    assert_eq!(hits(&mut em, "файл", PLAIN).len(), 3, "found unwhole");
}

#[test]
fn a_whole_word_s_edge_is_judged_by_the_base_of_the_cluster_beside_it() {
    let mut em = screen(
        40,
        6,
        &lines(&[
            "\u{2764}\u{fe0f}abc",
            "\u{26a0}\u{fe0f}Warning",
            "abc\u{2764}\u{fe0f}",
            "e\u{301}abc",
        ]),
    );
    assert_eq!(hits(&mut em, "abc", WORD), [(0, 2, 5), (2, 0, 3)]);
    assert_eq!(hits(&mut em, "Warning", WORD), [(1, 2, 9)]);
    assert_eq!(hits(&mut em, "abc\u{2764}", REGEX), [], "half a cluster");
}

#[test]
fn hangul_joins_a_word_and_thai_lao_khmer_and_myanmar_join_none() {
    let mut em = screen(
        40,
        6,
        &lines(&["한국어로", "ภาษาไทย", "ພາສາລາວ", "ភាសាខ្មែរ", "မြန်မာစာ"]),
    );
    assert_eq!(hits(&mut em, "한국어", WORD), [], "Korean spaces its words");
    assert_eq!(hits(&mut em, "ภาษา", WORD), [(1, 0, 4)]);
    assert_eq!(hits(&mut em, "ພາສາ", WORD), [(2, 0, 4)]);
    assert_eq!(hits(&mut em, "ភាសា", WORD).len(), 1);
    assert_eq!(hits(&mut em, "မြန်မာ", WORD).len(), 1);
}

#[test]
fn a_cjk_word_is_found_wherever_it_stands_and_a_latin_one_only_whole() {
    let mut em = screen(
        40,
        6,
        &lines(&["这是中文测试", "中abc文", "コンピュータプログラム", "abc"]),
    );
    assert_eq!(hits(&mut em, "中文", WORD), [(0, 4, 8)]);
    assert_eq!(hits(&mut em, "abc", WORD), [(1, 2, 5), (3, 0, 3)]);
    assert_eq!(hits(&mut em, "プログラム", WORD), [(2, 12, 22)]);
    assert_eq!(hits(&mut em, "ab", WORD), []);
}

#[test]
fn with_case_off_cyrillic_folds_and_with_it_on_it_does_not() {
    let mut em = screen(40, 4, "ЁЛКА и ёлка".as_bytes());
    assert_eq!(hits(&mut em, "ёлка", PLAIN), [(0, 0, 4), (0, 7, 11)]);
    let cased = SearchOptions {
        match_case: true,
        ..PLAIN
    };
    assert_eq!(hits(&mut em, "ёлка", cased), [(0, 7, 11)]);
}

#[test]
fn a_match_that_cuts_a_cluster_is_no_hit_and_hides_none_after_it() {
    let mut em = screen(40, 4, "ae\u{301}".as_bytes());
    assert_eq!(hits(&mut em, "e", PLAIN), [], "a base without its mark");
    // `ae` ends inside `é`; the match after it starts inside `ae`.
    assert_eq!(hits(&mut em, "ae|e\u{301}", REGEX), [(0, 1, 2)]);
}

#[test]
fn a_match_that_starts_inside_a_cluster_is_no_hit() {
    let mut em = screen(
        40,
        4,
        &lines(&["e\u{301}", "\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}"]),
    );
    assert_eq!(
        hits(&mut em, "\u{301}", PLAIN),
        [],
        "a mark without its base"
    );
    assert_eq!(hits(&mut em, "\u{1f467}", PLAIN), [], "half a ZWJ sequence");
    assert_eq!(
        hits(
            &mut em,
            "\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}",
            PLAIN
        )
        .len(),
        1,
        "the whole sequence"
    );
}

#[test]
fn hits_go_left_to_right_none_over_another() {
    let mut em = screen(40, 4, b"aaa");
    assert_eq!(hits(&mut em, "aa", PLAIN), [(0, 0, 2)]);
}

#[test]
fn a_match_goes_over_a_soft_wrap_and_never_over_a_line_break() {
    let mut em = screen(10, 4, b"hello world\r\nfoo\r\nbar");
    assert_eq!(hits(&mut em, "world", PLAIN), [(0, 6, 11)], "`worl` + `d`");
    assert_eq!(hits(&mut em, "foobar", PLAIN), []);
    assert_eq!(hits(&mut em, "o\\s*b", REGEX), []);
}

#[test]
fn a_bad_or_too_big_pattern_is_refused_and_an_empty_query_is_no_needle() {
    let refusal = |query: &str, options| Needle::new(query, options).map(Result::err);
    assert_eq!(refusal("a(", REGEX), Some(Some(Refusal::Syntax)));
    assert_eq!(refusal("a(", PLAIN), Some(None), "a literal is escaped");
    assert_eq!(
        refusal(r"(?:\w{100}){100}", REGEX),
        Some(Some(Refusal::TooBig))
    );
    assert_eq!(refusal("", PLAIN), None);

    let history = History {
        first: LineNo(0),
        live: LineNo(0),
        wipes: 0,
    };
    let refused = Finding::find(3, "a(", REGEX, Attempt::default(), history);
    assert_eq!(refused.rescan, None, "nothing is read");
    assert_eq!(
        refused.finding.findings(),
        Findings::Refused {
            asked: 3,
            query: "a(".into(),
            refusal: Refusal::Syntax
        }
    );
    let empty = Finding::find(4, "", PLAIN, Attempt::default(), history);
    assert_eq!(empty.rescan, None, "nothing is read");
    assert_eq!(
        empty.finding.findings(),
        Findings::Counted {
            asked: 4,
            query: String::new(),
            count: 0,
            current: None,
            scanning: false,
            capped: false
        }
    );
}

#[test]
fn packed_blocks_give_the_hits_unpacked_ones_gave() {
    let mut em = emulator(40, 5);
    let printed: Vec<String> = (0..700)
        .map(|i| match i % 4 {
            0 => format!("файл {i} мой файл."),
            1 => format!("这是中文测试 {i}"),
            2 => format!("\u{2764}\u{fe0f} wide 中文 {i} файлы"),
            _ => format!("plain {i}"),
        })
        .collect();
    feed(&mut em, printed.join("\r\n").as_bytes());
    let queries = [
        ("файл", WORD),
        ("中文", WORD),
        ("ФАЙЛ\\w*", REGEX),
        ("\u{2764}\u{fe0f} wide", PLAIN),
    ];
    let read = |em: &mut VtEmulator| -> Vec<Vec<(u64, u32, u32)>> {
        queries
            .iter()
            .map(|&(query, options)| hits(em, query, options))
            .collect()
    };
    let unpacked = read(&mut em);
    assert!(
        unpacked.iter().all(|hits| hits.len() >= 175),
        "{unpacked:?}"
    );
    let mut packed = 0;
    while let Some(job) = em.take_pack_job() {
        em.install_packed(pack(&job));
        packed += 1;
    }
    assert!(packed >= 2, "closed blocks were packed: {packed}");
    assert_eq!(read(&mut em), unpacked);
}

#[test]
fn a_find_that_offers_the_selection_searches_it_when_it_lies_within_one_line() {
    let mut em = screen(20, 4, &lines(&["hello world", "next"]));
    let point = |line, col| TextPoint {
        line: LineNo(line),
        col,
    };
    let selection = |start, end| {
        let unit = Unit { start, end };
        Some((Selection::new(unit, Kind::Cells, false), 20))
    };
    let find = |offered| Search::Find {
        query: "typed".to_string(),
        options: PLAIN,
        offered,
        asked: 1,
    };
    let query = |search: Search| match search {
        Search::Find { query, .. } => query,
        other => panic!("{other:?}"),
    };
    let word = selection(point(0, 6), point(0, 11));
    assert_eq!(query(offer(find(true), &mut em, word)), "world");
    assert_eq!(query(offer(find(false), &mut em, word)), "typed");
    let lines = selection(point(0, 6), point(1, 2));
    assert_eq!(query(offer(find(true), &mut em, lines)), "typed");
    assert_eq!(query(offer(find(true), &mut em, None)), "typed");
    assert_eq!(offer(Search::Older, &mut em, None), Search::Older);
}

#[test]
fn a_chunk_stops_past_its_text_and_a_query_tried_at_every_char_costs_its_tries() {
    // Three lines of 256 rows of 1100 columns, 281 600 bytes each, then a
    // short one.
    let mut em = emulator(1100, 2);
    let long = "x".repeat(1100 * 256);
    feed(&mut em, lines(&[&long, &long, &long, "end"]).as_slice());
    let chunk = |query: &str, options| Chunk {
        attempt: Attempt::default(),
        needle: Needle::new(query, options)
            .expect("a query")
            .expect("a needle"),
        from: LineNo(2),
        room: CAP,
    };
    let read = chunk("y", PLAIN).read(&mut em);
    assert_eq!(read.next, Some(LineNo(0)), "two lines read: past its text");
    // `y*` matches nothing at every char of a line, each one a try.
    let tried = chunk("y*", REGEX).read(&mut em);
    assert_eq!(tried.next, Some(LineNo(1)), "one line read");
    assert_eq!(tried.hits, []);
}

// --- Runs ----------------------------------------------------------------------

#[test]
fn runs_share_their_hits_split_by_line_and_merge_past_their_most() {
    let runs =
        Runs::of((0..100).map(|line| Run::of(Arc::from([hit(line, 0, 1), hit(line, 5, 6)]))));
    assert!(runs.runs.len() <= RUNS, "{} runs", runs.runs.len());
    assert_eq!(runs.len(), 200);
    assert!(runs.iter().is_sorted());
    assert!(
        Arc::ptr_eq(&runs.clone().runs, &runs.runs),
        "a clone shares"
    );

    let lines = |hits: &Runs| hits.iter().map(|hit| hit.line.0).collect::<Vec<_>>();
    let before = runs.before(LineNo(40));
    let from = runs.from(LineNo(40));
    assert_eq!(
        lines(&before),
        (0..40).flat_map(|l| [l, l]).collect::<Vec<_>>()
    );
    assert_eq!(
        lines(&from),
        (40..100).flat_map(|l| [l, l]).collect::<Vec<_>>()
    );
    assert_eq!(before.then(&from), runs);
    let within: Vec<u64> = runs
        .within(LineNo(10)..=LineNo(12))
        .map(|hit| hit.line.0)
        .collect();
    assert_eq!(within, [10, 10, 11, 11, 12, 12]);
    assert_eq!(
        runs.newest(3).iter().copied().collect::<Vec<_>>(),
        [hit(98, 5, 6), hit(99, 0, 1), hit(99, 5, 6)]
    );
    assert_eq!(runs.below(&hit(50, 5, 6)), 101);
    assert_eq!(runs.at(101), Some(hit(50, 5, 6)));
}

#[test]
fn a_part_of_runs_shares_their_hits_and_runs_rebuilt_unchanged_pair_up() {
    let runs =
        Runs::of((0..100).map(|line| Run::of(Arc::from([hit(line, 0, 1), hit(line, 5, 6)]))));
    let last = |runs: &Runs| runs.runs.last().cloned().expect("a run");
    // The newest hits of a long run are no copy of it.
    let newest = runs.newest(1);
    assert!(Arc::ptr_eq(&last(&newest).hits, &last(&runs).hits));
    assert_eq!(&*last(&newest), [hit(99, 5, 6)]);
    // What a screen's change rebuilds with nothing new in it shares every
    // run: told apart from the past run by run, not hit by hit.
    let rebuilt = runs
        .from(LineNo(0))
        .before(LineNo(1000))
        .then(&Runs::default());
    assert!(!Arc::ptr_eq(&rebuilt.runs, &runs.runs), "rebuilt");
    assert_eq!(rebuilt.runs.len(), runs.runs.len());
    assert!(rebuilt
        .runs
        .iter()
        .zip(runs.runs.iter())
        .all(|(run, its)| run.same(its)));
    assert_eq!(rebuilt, runs);
    assert_ne!(rebuilt, runs.from(LineNo(1)).then(&runs.before(LineNo(1))));
}

// --- A view's search -------------------------------------------------------------

/// A view's search on a screen, driven as the views and its feeder drive
/// it: every rescan and chunk it asks for read at once, every hit it
/// reveals kept.
struct Driven {
    em: VtEmulator,
    finding: Finding,
    last: Attempt,
    revealed: Vec<Hit>,
}

impl Driven {
    fn find(em: VtEmulator, query: &str, options: SearchOptions) -> Driven {
        let attempt = Attempt::default().next();
        let change = Finding::find(1, query, options, attempt, History::of(&em));
        let mut driven = Driven {
            em,
            finding: change.finding.clone(),
            last: attempt,
            revealed: Vec::new(),
        };
        driven.apply(change);
        driven
    }

    /// `change`, then every chunk its reading asks for.
    fn apply(&mut self, change: Change) {
        self.take(change);
        while let Some((finding, chunk)) = self.finding.chunk() {
            self.finding = finding;
            let scanned = chunk.read(&mut self.em);
            let change = self
                .finding
                .scanned(chunk.attempt, &scanned)
                .expect("its own chunk");
            self.take(change);
        }
    }

    /// `change`, and the rescan it asks for; what the page would be told
    /// is read after each.
    fn take(&mut self, change: Change) {
        self.finding = change.finding;
        self.finding.findings();
        self.revealed.extend(change.reveal);
        if let Some(rescan) = change.rescan {
            let scanned = rescan.read(&mut self.em);
            let change = self
                .finding
                .rescanned(rescan.attempt, rescan.from, &scanned.hits)
                .expect("its own rescan");
            self.take(change);
        }
    }

    /// The program prints `bytes`; the screen changes.
    fn print(&mut self, bytes: &[u8]) {
        let change = self.changed(bytes);
        self.apply(change);
    }

    /// The program prints `bytes` while it holds an update open: the
    /// screen changes, and no chunk is asked for.
    fn held(&mut self, bytes: &[u8]) {
        let change = self.changed(bytes);
        self.take(change);
    }

    fn changed(&mut self, bytes: &[u8]) -> Change {
        feed(&mut self.em, bytes);
        self.em.close_frame();
        self.last = self.last.next();
        self.finding.moved(History::of(&self.em), self.last)
    }

    fn step(&mut self, toward: Toward) {
        let change = self.finding.step(toward);
        self.apply(change);
    }

    fn current(&self) -> Option<Hit> {
        self.finding.found().current
    }

    /// Its count, its current hit's place, and whether it is scanning or
    /// capped.
    fn counted(&self) -> (u32, Option<u32>, bool, bool) {
        match self.finding.findings() {
            Findings::Counted {
                count,
                current,
                scanning,
                capped,
                ..
            } => (count, current, scanning, capped),
            other => panic!("{other:?}"),
        }
    }
}

#[test]
fn a_find_stands_on_the_newest_hit_and_reveals_it_once() {
    let em = screen(20, 4, &lines(&["alpha 1", "alpha 2", "alpha 3", "beta"]));
    let mut search = Driven::find(em, "alpha", PLAIN);
    assert_eq!(search.current(), Some(hit(2, 0, 5)));
    assert_eq!(search.revealed, [hit(2, 0, 5)]);
    assert_eq!(search.counted(), (3, Some(1), false, false));
    search.print(b"\r\nalpha 4");
    assert_eq!(search.revealed.len(), 1, "output reveals nothing");
}

#[test]
fn a_hit_output_brings_after_the_find_s_reading_reveals_nothing() {
    let em = screen(20, 4, &lines(&["beta", "gamma"]));
    let mut search = Driven::find(em, "alpha", PLAIN);
    assert_eq!(search.counted(), (0, None, false, false));
    search.print(b"\r\nalpha");
    assert_eq!(
        search.current(),
        Some(hit(2, 0, 5)),
        "the newest is current"
    );
    assert_eq!(search.revealed, [], "the view does not move");
}

#[test]
fn a_step_goes_one_hit_older_or_newer_round_both_ends_and_reveals_it() {
    let em = screen(20, 4, &lines(&["alpha 1", "alpha 2", "alpha 3"]));
    let mut search = Driven::find(em, "alpha", PLAIN);
    let mut stepped = Vec::new();
    for toward in [
        Toward::Older,
        Toward::Older,
        Toward::Older,
        Toward::Newer,
        Toward::Newer,
    ] {
        search.step(toward);
        stepped.push(search.current().map(|hit| hit.line.0));
    }
    let lines = [Some(1), Some(0), Some(2), Some(0), Some(1)];
    assert_eq!(stepped, lines, "round both ends");
    assert_eq!(search.revealed.len(), 1 + 5, "each step reveals");
    assert_eq!(search.revealed.last(), Some(&hit(1, 0, 5)));
    assert_eq!(search.counted(), (3, Some(2), false, false));
}

#[test]
fn new_output_grows_the_count_and_leaves_the_current_hit_where_it_is() {
    let em = screen(20, 4, &lines(&["alpha 1", "alpha 2", "alpha 3"]));
    let mut search = Driven::find(em, "alpha", PLAIN);
    search.step(Toward::Older);
    let current = search.current();
    search.print(b"\r\nalpha 4\r\nalpha 5\r\nbeta\r\nbeta");
    assert_eq!(search.current(), current, "the same hit");
    assert_eq!(search.counted(), (5, Some(4), false, false));
    assert_eq!(search.revealed.len(), 2, "output reveals nothing");
}

#[test]
fn eviction_drops_the_hits_it_takes_and_a_current_one_gives_way_to_the_next() {
    let em = screen(20, 4, &lines(&["alpha 0", "alpha 1", "x", "x", "x", "x"]));
    let mut search = Driven::find(em, "alpha", PLAIN);
    assert!(
        History::of(&search.em).live > LineNo(1),
        "the hits are history's"
    );
    search.step(Toward::Older);
    assert_eq!(search.current(), Some(hit(0, 0, 5)));
    let revealed = search.revealed.len();
    // A thousand rows of history: the first lines go.
    let mut output = "\r\nx".repeat(1100);
    output.push_str("\r\nalpha 2\r\nalpha 3\r\nx");
    search.print(output.as_bytes());
    assert!(search.em.view().first() > LineNo(1), "evicted");
    let next = search.current().expect("a hit");
    assert_eq!(search.finding.found().count(), 2);
    let oldest = search
        .finding
        .found()
        .within(LineNo(0)..=LineNo(u64::MAX))
        .next();
    assert_eq!(Some(&next), oldest, "the oldest hit newer than it");
    assert_eq!(search.counted(), (2, Some(2), false, false));
    assert_eq!(search.revealed.len(), revealed, "no reveal");
}

const REDRAW: &[u8] = b"\x1b[2J\x1b[H\x1b[3J";

/// A styled dialog wider and longer than a 20 × 6 screen, its first item
/// holding the word on even reprints only.
fn dialog(reprint: usize) -> Vec<u8> {
    let mut lines = vec!["\x1b[36m╭──────────────────╮\x1b[0m".to_string()];
    for i in 0..26 {
        lines.push(match i % 4 {
            0 => format!("\x1b[1mitem {i}\x1b[0m alpha"),
            1 => String::new(),
            2 => format!("line {i} beta alpha"),
            _ => format!("中文 wide {i} gamma"),
        });
    }
    if reprint % 2 == 1 {
        lines[1] = "\x1b[1mitem 0\x1b[0m omega".to_string();
    }
    lines.push("\x1b[36m╰──────────────────╯\x1b[0m".to_string());
    lines.join("\r\n").into_bytes()
}

#[test]
fn fifty_wipes_and_reprints_keep_the_query_and_the_current_hit_and_read_the_history_again() {
    let em = screen(20, 6, &dialog(0));
    let mut search = Driven::find(em, "alpha", PLAIN);
    for _ in 0..3 {
        search.step(Toward::Older);
    }
    let current = search.current();
    let top = History::of(&search.em).live;
    assert!(current.is_some_and(|hit| hit.line < top), "in the history");
    let place = search.counted().1;
    for reprint in 1..=50 {
        search.print(&[REDRAW, &dialog(reprint)].concat());
        let count = hits(&mut search.em, "alpha", PLAIN).len() as u32;
        assert_eq!(search.current(), current, "reprint {reprint}");
        assert_eq!(
            search.counted(),
            (count, place, false, false),
            "reprint {reprint}"
        );
        assert!(
            matches!(search.finding.findings(), Findings::Counted { ref query, .. } if query == "alpha")
        );
    }
}

#[test]
fn a_reading_after_a_wipe_keeps_the_hits_output_brought_while_it_read() {
    let em = screen(20, 6, &dialog(0));
    let mut search = Driven::find(em, "alpha", PLAIN);
    // A wipe and a reprint: the history's reading starts again, its chunk
    // not read yet.
    search.held(&[REDRAW, &dialog(1)].concat());
    // Output while it reads: lines holding the word go up into the history.
    search.print(b"\r\nalpha new\r\nalpha new\r\nx\r\nx\r\nx\r\nx\r\nx\r\nx");
    let count = hits(&mut search.em, "alpha", PLAIN).len() as u32;
    assert_eq!(search.counted().0, count);
}

#[test]
fn a_chunk_read_before_an_eviction_keeps_none_of_the_lines_it_took() {
    let mut em = emulator(20, 4);
    feed(&mut em, vec!["alpha"; 1000].join("\r\n").as_bytes());
    let attempt = Attempt::default().next();
    let find = Finding::find(1, "alpha", PLAIN, attempt, History::of(&em));
    let mut search = Driven {
        em,
        finding: find.finding.clone(),
        last: attempt,
        revealed: Vec::new(),
    };
    search.take(find);
    let (finding, chunk) = search.finding.chunk().expect("the history's chunk");
    search.finding = finding;
    let scanned = chunk.read(&mut search.em);
    // Output evicts lines the chunk read before its result comes back.
    search.print("\r\nx".repeat(50).as_bytes());
    assert!(search.em.view().first() > LineNo(40), "evicted");
    let change = search
        .finding
        .scanned(attempt, &scanned)
        .expect("its own chunk");
    search.apply(change);
    let count = hits(&mut search.em, "alpha", PLAIN).len() as u32;
    assert_eq!(search.counted(), (count, Some(1), false, false));
}

#[test]
fn an_eviction_of_what_a_reading_after_a_wipe_had_left_ends_it() {
    let em = screen(20, 4, &lines(&["alpha", "alpha", "x", "x", "x", "x"]));
    let mut search = Driven::find(em, "alpha", PLAIN);
    assert_eq!(search.current(), Some(hit(1, 0, 5)));
    search.held(&[REDRAW, &lines(&["alpha", "alpha", "x", "x", "x", "x"])].concat());
    // A thousand rows of history: every line the reading had left goes.
    search.held("\r\nx".repeat(1100).as_bytes());
    assert_eq!(search.finding.chunk(), None, "the reading is over");
    assert_eq!(search.counted(), (0, None, false, false));
}

#[test]
fn a_chunk_read_before_lines_came_back_to_the_screen_keeps_none_of_them() {
    let mut em = emulator(20, 4);
    feed(&mut em, vec!["alpha"; 20].join("\r\n").as_bytes());
    let attempt = Attempt::default().next();
    let find = Finding::find(1, "alpha", PLAIN, attempt, History::of(&em));
    let mut search = Driven {
        em,
        finding: find.finding.clone(),
        last: attempt,
        revealed: Vec::new(),
    };
    search.take(find);
    let (finding, chunk) = search.finding.chunk().expect("the history's chunk");
    search.finding = finding;
    let scanned = chunk.read(&mut search.em);
    // A taller screen pulls lines the chunk read back from the history.
    search.em.resize(20, 10);
    search.print(b"");
    let change = search
        .finding
        .scanned(attempt, &scanned)
        .expect("its own chunk");
    search.apply(change);
    assert_eq!(search.counted().0, 20);
}

#[test]
fn past_the_cap_the_newest_hits_stay_and_the_reading_stops() {
    let mut em = emulator(250, 4);
    let row = "x".repeat(250);
    feed(&mut em, vec![row.as_str(); 420].join("\r\n").as_bytes());
    let search = Driven::find(em, "x", PLAIN);
    // 105 000 hits: the oldest 5 000, twenty lines' worth, go.
    assert_eq!(search.counted(), (CAP as u32, Some(1), false, true));
    let found = search.finding.found();
    let oldest = found.within(LineNo(0)..=LineNo(u64::MAX)).next();
    assert_eq!(oldest, Some(&hit(20, 0, 1)));
}

#[test]
fn a_late_chunk_or_rescan_of_another_attempt_changes_nothing() {
    let mut em = screen(20, 4, &lines(&["alpha 1", "alpha 2", "x", "x", "x", "x"]));
    let (late, attempt) = (Attempt::default(), Attempt::default().next());
    let find = Finding::find(1, "alpha", PLAIN, attempt, History::of(&em));
    let (finding, chunk) = find.finding.chunk().expect("the history's first chunk");
    let scanned = chunk.read(&mut em);
    assert_eq!(finding.scanned(late, &scanned), None);
    assert_eq!(finding.rescanned(late, LineNo(0), &scanned.hits), None);
    let taken = finding.scanned(attempt, &scanned);
    assert_eq!(taken.map(|change| change.finding.found().count()), Some(2));
}

#[test]
fn a_line_is_matched_as_it_reads_an_empty_cell_a_space_and_no_blanks_at_its_end() {
    let mut em = screen(20, 4, b"a\x1b[2Cb   \r\nnext");
    assert_eq!(hits(&mut em, "a  b", PLAIN), [(0, 0, 4)]);
    assert_eq!(hits(&mut em, "b$", REGEX), [(0, 3, 4)]);
    assert_eq!(hits(&mut em, " ", PLAIN), [(0, 1, 2), (0, 2, 3)]);
}

#[test]
fn the_hits_drawn_on_lines_are_found_and_the_current_one_current() {
    let em = screen(20, 4, &lines(&["alpha 1", "alpha 2", "alpha 3"]));
    let mut search = Driven::find(em, "alpha", PLAIN);
    search.step(Toward::Older);
    let kinds: Vec<(u64, HighlightKind)> = search
        .finding
        .found()
        .highlights(LineNo(1)..=LineNo(2))
        .map(|highlight| (highlight.start.line.0, highlight.kind))
        .collect();
    let want = [(1, HighlightKind::FoundCurrent), (2, HighlightKind::Found)];
    assert_eq!(kinds, want);
}

#[test]
fn a_revealed_row_stands_five_rows_inside_the_view_or_the_view_stays() {
    // Twenty rows from row 100: rows 105 to 114 are five rows inside.
    assert_eq!(reveal(105, 100, 20), 100);
    assert_eq!(reveal(114, 100, 20), 100);
    assert_eq!(
        reveal(104, 100, 20),
        90,
        "from above: five above the bottom"
    );
    assert_eq!(reveal(115, 100, 20), 110, "from below: five below the top");
    // A short view keeps less than half of it.
    assert_eq!(reveal(10, 50, 3), 9);
    assert_eq!(reveal(51, 50, 3), 50);
}
