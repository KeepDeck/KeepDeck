//! The search's rules, on what keepdeck-vt read from real bytes: the needle
//! and its hits, the bucket summary, bounded pages, navigation and races.

use keepdeck_vt::{pack, LineNo, Toward, VtEmulator};

use super::*;
use crate::domain::attempt::Attempt;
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

fn lines(lines: &[&str]) -> Vec<u8> {
    lines.join("\r\n").into_bytes()
}

fn raw_hits(em: &mut VtEmulator, query: &str, options: SearchOptions) -> Vec<Hit> {
    let needle = Needle::new(query, options)
        .expect("a query")
        .expect("a needle");
    let mut hits = Vec::new();
    let mut clusters = Vec::new();
    em.scan(LineNo(u64::MAX), Toward::Older, |line, read| {
        needle.walk(line, read, &mut clusters, |hit| hits.push(hit));
        std::ops::ControlFlow::Continue(())
    });
    hits.sort_unstable();
    hits
}

fn hits(em: &mut VtEmulator, query: &str, options: SearchOptions) -> Vec<(u64, u32, u32)> {
    raw_hits(em, query, options)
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
    assert_eq!(hits(&mut em, "ae|e\u{301}", REGEX), [(0, 1, 2)]);
}

#[test]
fn a_match_that_starts_inside_a_cluster_is_no_hit() {
    let mut em = screen(
        40,
        4,
        &lines(&["e\u{301}", "\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}"]),
    );
    assert_eq!(hits(&mut em, "\u{301}", PLAIN), [], "a mark without its base");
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
        lost: false,
    };
    let refused = Finding::find(3, "a(", REGEX, Attempt::default(), history);
    assert_eq!(
        refused.finding.findings(),
        Findings::Refused {
            asked: 3,
            query: "a(".into(),
            refusal: Refusal::Syntax
        }
    );
    let empty = Finding::find(4, "", PLAIN, Attempt::default(), history);
    assert_eq!(
        empty.finding.findings(),
        Findings::Counted {
            asked: 4,
            query: String::new(),
            count: 0,
            current: None,
            scanning: false,
            incomplete: false,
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
        queries.iter().map(|&(query, options)| hits(em, query, options)).collect()
    };
    let unpacked = read(&mut em);
    assert!(unpacked.iter().all(|hits| hits.len() >= 175), "{unpacked:?}");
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

/// The query of a Find that offers a rectangle between cells `anchor` and
/// `head` of line 0, in a view 5 wide.
fn offered_rectangle(em: &mut VtEmulator, anchor: u32, head: u32) -> String {
    let at = |col| {
        Unit::at(TextPoint {
            line: LineNo(0),
            col,
        })
    };
    let rect = Selection::new(at(anchor), Kind::Cells, true).to(at(head));
    let find = Search::Find {
        query: "typed".to_string(),
        options: PLAIN,
        offered: true,
        asked: 1,
    };
    match offer(find, em, Some((rect, 5))) {
        Search::Find { query, .. } => query,
        other => panic!("{other:?}"),
    }
}

/// The two diagonals of columns 3 to 4 over both rows of a line 5 wide, each
/// from either corner.
const DIAGONALS: [(u32, u32); 4] = [(3, 9), (9, 3), (4, 8), (8, 4)];

#[test]
fn a_find_searches_an_offered_rectangle_whose_rows_below_the_first_are_blank() {
    // `abcde` and `fg`: on the screen, and in the history, whose lines the
    // view breaks at its own width.
    let mut shown = screen(5, 4, b"abcdefg");
    let mut history = screen(20, 2, &lines(&["abcdefg", "1", "2", "3"]));
    assert!(history.view().live() > LineNo(0), "the line left the screen");
    for em in [&mut shown, &mut history] {
        for (anchor, head) in DIAGONALS {
            assert_eq!(offered_rectangle(em, anchor, head), "d", "{anchor} to {head}");
        }
    }
}

#[test]
fn a_find_keeps_its_query_when_an_offered_rectangle_has_text_in_two_rows() {
    // `abcde` and `fghij`: "d" and "i" are two lines of text.
    let mut em = screen(5, 4, b"abcdefghij");
    for (anchor, head) in DIAGONALS {
        assert_eq!(offered_rectangle(&mut em, anchor, head), "typed", "{anchor} to {head}");
    }
}

#[test]
fn a_chunk_stops_past_its_text_and_a_query_tried_at_every_char_costs_its_tries() {
    let mut em = emulator(1100, 2);
    let long = "x".repeat(1100 * 256);
    feed(&mut em, lines(&[&long, &long, &long, "end"]).as_slice());
    let chunk = |query: &str, options| Chunk {
        attempt: Attempt::default(),
        needle: Needle::new(query, options)
            .expect("a query")
            .expect("a needle"),
        from: LineNo(2),
        resume: None,
        refused: None,
    };
    let read = chunk("y", PLAIN).read(&mut em);
    assert_eq!(read.next, Some(LineNo(0)), "two lines read: past its text");
    let tried = chunk("y*", REGEX).read(&mut em);
    assert_eq!(tried.next, Some(LineNo(1)), "one line read");
    assert!(tried.counts.is_empty());
}

#[test]
fn a_long_word_a_match_starts_inside_is_not_read_again_from_each_of_its_characters() {
    let mut em = emulator(1100, 2);
    let long = format!("x{}", "e".repeat(1100 * 256 - 1));
    feed(&mut em, lines(&[&long, &long, &long, "end"]).as_slice());
    let options = SearchOptions {
        whole_word: true,
        ..REGEX
    };
    let chunk = Chunk {
        attempt: Attempt::default(),
        needle: Needle::new("e.*", options)
            .expect("a query")
            .expect("a needle"),
        from: LineNo(2),
        resume: None,
        refused: None,
    };
    let read = chunk.read(&mut em);
    assert_eq!(read.next, Some(LineNo(0)), "two lines read, as with no match");
    assert!(read.counts.is_empty());

    // A hit before and after the retried suffixes must be counted only once.
    let mixed = format!("ok {}ok", "xe ".repeat(800));
    let mut em = screen(120, 2, lines(&[&mixed, "end", "last"]).as_slice());
    let repeated = Chunk { from: LineNo(0), ..chunk.clone() }.read(&mut em);
    assert_eq!(repeated.next, None);
    assert!(repeated.counts.is_empty());
    let mut part = Chunk {
        needle: Needle::new("e.*|ok", options).expect("a query").expect("a needle"),
        from: LineNo(0),
        ..chunk
    };
    let first = part.read(&mut em);
    assert!(first.resume.is_some());
    assert!(first.counts.is_empty());
    part.resume = first.resume;
    let last = part.read(&mut em);
    assert_eq!(last.next, None);
    assert_eq!(last.counts, vec![(LineNo(0), 2)]);
}

// --- Buckets -------------------------------------------------------------------

#[test]
fn bucket_indexing_below_base_is_safe_after_trimming() {
    let mut buckets = super::buckets::Buckets::new(3, 6);
    buckets.add(3, 2);
    buckets.add(5, 4);
    assert!(!buckets.in_range(0));
    assert_eq!(buckets.count(0), 0);
    assert_eq!(buckets.count(2), 0);
    buckets.trim_before_bucket(4);
    assert!(!buckets.in_range(0));
    assert!(!buckets.in_range(3));
    assert_eq!(buckets.count(3), 0);
    assert_eq!(buckets.count(5), 4);
    assert_eq!(buckets.total, 4);
}

#[test]
fn a_table_of_buckets_over_many_groups_is_told_as_one() {
    let mut buckets = super::buckets::Buckets::new(250, 300);
    for (bucket, count) in [(255, 1), (256, 2), (700, 4), (1030, 8)] {
        buckets.add(bucket, count);
    }
    let before = buckets.clone();
    buckets.set(256, 0);
    assert_eq!((before.count(256), before.total), (2, 15), "a copy keeps its own");
    assert_eq!((buckets.count(256), buckets.total), (0, 13));
    let newer = [0, 254, 255, 699, 700, 1030, 2000].map(|at| buckets.newer_than_bucket(at));
    assert_eq!(newer, [13, 13, 12, 12, 8, 0, 0]);
    let after = [0, 255, 700, 1030].map(|at| buckets.nonempty_after(at));
    assert_eq!(after, [Some(255), Some(700), Some(1030), None]);
    let older = [5000, 1030, 700, 255].map(|at| buckets.nonempty_before(at));
    assert_eq!(older, [Some(1030), Some(700), Some(255), None]);

    buckets.trim_before_bucket(256);
    buckets.truncate_to(1030);
    assert_eq!((buckets.total, buckets.range_end()), (4, 1030));
    assert_eq!(buckets.oldest_nonempty(), Some(700));
    assert_eq!(buckets.newest_nonempty(), Some(700));
    buckets.ensure_to(1040);
    assert_eq!(buckets.count(1030), 0, "what was cut off does not come back");
}

// --- A view's search -------------------------------------------------------------

struct Driven {
    em: VtEmulator,
    finding: Finding,
    last: Attempt,
    revealed: Vec<Hit>,
    pages_seen: usize,
    max_page_hits: usize,
}

impl Driven {
    fn find(em: VtEmulator, query: &str, options: SearchOptions) -> Driven {
        let mut driven = Driven::begin(em, query, options);
        driven.drain();
        driven
    }

    /// A Find with its first pages read, and nothing of the history yet.
    fn begin(em: VtEmulator, query: &str, options: SearchOptions) -> Driven {
        let attempt = Attempt::default().next();
        let change = Finding::find(1, query, options, attempt, History::of(&em));
        let mut driven = Driven {
            em,
            finding: change.finding.clone(),
            last: attempt,
            revealed: Vec::new(),
            pages_seen: 0,
            max_page_hits: 0,
        };
        driven.take(change);
        driven
    }

    fn apply(&mut self, change: Change) {
        self.take(change);
        self.drain();
    }

    fn drain(&mut self) {
        while self.read_on() {}
    }

    /// Reads the next chunk of the history, if any is left.
    fn read_on(&mut self) -> bool {
        let Some((finding, chunk)) = self.finding.chunk() else {
            return false;
        };
        self.finding = finding;
        let scanned = chunk.read(&mut self.em);
        let change = self
            .finding
            .scanned(chunk.attempt, &scanned)
            .expect("its own chunk");
        self.take(change);
        true
    }

    fn take(&mut self, change: Change) {
        self.take_with(change, false);
    }

    fn take_with(&mut self, change: Change, reverse: bool) {
        self.finding = change.finding;
        self.finding.findings();
        self.revealed.extend(change.reveal);
        let mut pages = change.pages;
        if reverse {
            pages.reverse();
        }
        for page in pages {
            let scanned = page.read(&mut self.em);
            self.pages_seen += 1;
            self.max_page_hits = self.max_page_hits.max(scanned.hits.len());
            let change = self
                .finding
                .page_scanned(&page, &scanned)
                .expect("its own page");
            self.take_with(change, reverse);
        }
    }

    fn print(&mut self, bytes: &[u8]) {
        let change = self.moved(bytes);
        self.apply(change);
    }

    fn moved(&mut self, bytes: &[u8]) -> Change {
        feed(&mut self.em, bytes);
        self.em.close_frame();
        self.last = self.last.next();
        let shifts = self.em.take_shifts();
        self.finding
            .moved(History::of(&self.em), &shifts, self.last)
    }

    fn step(&mut self, toward: Toward) {
        let change = self.finding.step(toward);
        self.apply(change);
    }

    fn current(&self) -> Option<Hit> {
        self.finding.found().current()
    }

    fn counted(&self) -> (u32, Option<u32>, bool) {
        match self.finding.findings() {
            Findings::Counted {
                count,
                current,
                scanning,
                ..
            } => (count, current, scanning),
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
    assert_eq!(search.counted(), (3, Some(1), false));
    search.print(b"\r\nalpha 4");
    assert_eq!(search.revealed.len(), 1, "output reveals nothing");
}

#[test]
fn a_hit_output_brings_after_the_find_s_reading_reveals_nothing() {
    let em = screen(20, 4, &lines(&["beta", "gamma"]));
    let mut search = Driven::find(em, "alpha", PLAIN);
    assert_eq!(search.counted(), (0, None, false));
    search.print(b"\r\nalpha");
    assert_eq!(
        search.current(),
        Some(hit(2, 0, 5)),
        "the newest is current"
    );
    assert_eq!(search.revealed, [], "the view does not move");
}

#[test]
fn a_hit_output_after_the_first_reading_of_empty_history_does_not_reveal() {
    let mut em = emulator(20, 4);
    em.set_history_limit(100_000);
    let text = (0..5000)
        .map(|i| format!("line {i}"))
        .collect::<Vec<_>>()
        .join("\r\n");
    feed(&mut em, text.as_bytes());
    em.close_frame();
    let mut search = Driven::find(em, "alpha", PLAIN);
    assert_eq!(search.counted(), (0, None, false));
    search.print(b"\r\nalpha first");
    assert_eq!(search.current(), Some(hit(5000, 0, 5)));
    assert_eq!(search.revealed, [], "the completed reading spent reveal");
    search.print(b"\r\nalpha second");
    assert_eq!(search.current(), Some(hit(5000, 0, 5)));
    assert_eq!(search.revealed, []);
}

#[test]
fn a_hit_brought_during_the_first_reading_reveals_only_once() {
    let mut em = emulator(20, 4);
    em.set_history_limit(100_000);
    let text = (0..5000)
        .map(|i| format!("line {i}"))
        .collect::<Vec<_>>()
        .join("\r\n");
    feed(&mut em, text.as_bytes());
    em.close_frame();
    let attempt = Attempt::default().next();
    let find = Finding::find(1, "alpha", PLAIN, attempt, History::of(&em));
    let mut search = Driven {
        em,
        finding: find.finding.clone(),
        last: attempt,
        revealed: Vec::new(),
        pages_seen: 0,
        max_page_hits: 0,
    };
    search.take(find);
    assert!(search.counted().2, "history still being read");
    let change = search.moved(b"\r\nalpha first");
    search.take(change);
    assert_eq!(
        search.revealed,
        [hit(5000, 0, 5)],
        "the Find's first hit is revealed"
    );
    search.drain();
    assert_eq!(search.counted(), (1, Some(1), false));
    search.print(b"\r\nalpha second");
    assert_eq!(search.current(), Some(hit(5000, 0, 5)));
    assert_eq!(search.revealed, [hit(5000, 0, 5)], "only the first reveals");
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
    assert_eq!(stepped, [Some(1), Some(0), Some(2), Some(0), Some(1)]);
    assert_eq!(search.revealed.len(), 1 + 5, "each step reveals");
    assert_eq!(search.counted(), (3, Some(2), false));
}

#[test]
fn a_step_waits_for_the_first_reading_of_the_history_to_come_to_its_hit() {
    let text = (0..10_000)
        .map(|i| match i {
            10 | 5000 | 9990 => format!("alpha {i}"),
            _ => format!("line {i}"),
        })
        .collect::<Vec<_>>()
        .join("\r\n");
    // The nearest older hit is known before all is read, the oldest is not.
    for (toward, line, scanning, place) in [
        (Toward::Older, 5000, true, 2),
        (Toward::Newer, 10, false, 3),
    ] {
        let mut em = emulator(20, 4);
        em.set_history_limit(100_000);
        feed(&mut em, text.as_bytes());
        em.close_frame();
        let mut search = Driven::begin(em, "alpha", PLAIN);
        let newest = hit(9990, 0, 5);
        let change = search.finding.step(toward);
        search.take(change);
        assert_eq!(search.current(), Some(newest), "{toward:?}: not round to it");
        assert_eq!(search.revealed, [newest], "{toward:?}");

        while search.finding.stepping() {
            assert!(search.read_on(), "{toward:?}: read to the end");
        }
        assert_eq!(search.current(), Some(hit(line, 0, 5)), "{toward:?}");
        assert_eq!(search.revealed, [newest, hit(line, 0, 5)], "{toward:?}");
        assert_eq!(search.counted().2, scanning, "{toward:?}");
        search.drain();
        assert_eq!(search.counted(), (3, Some(place), false), "{toward:?}");
    }
}

#[test]
fn several_hits_on_one_line_step_in_order_in_both_directions() {
    let em = screen(20, 4, &lines(&["alpha alpha alpha", "alpha"]));
    let mut search = Driven::find(em, "alpha", PLAIN);
    assert_eq!(search.current(), Some(hit(1, 0, 5)));
    assert_eq!(search.counted(), (4, Some(1), false));
    search.step(Toward::Newer);
    assert_eq!(search.current(), Some(hit(0, 0, 5)), "wraps to oldest");
    search.step(Toward::Newer);
    assert_eq!(search.current(), Some(hit(0, 6, 11)));
    search.step(Toward::Newer);
    assert_eq!(search.current(), Some(hit(0, 12, 17)));
    search.step(Toward::Older);
    assert_eq!(search.current(), Some(hit(0, 6, 11)));
    search.step(Toward::Older);
    assert_eq!(search.current(), Some(hit(0, 0, 5)));
    search.step(Toward::Older);
    assert_eq!(search.current(), Some(hit(1, 0, 5)));
}

#[test]
fn new_output_grows_the_count_and_leaves_the_current_hit_where_it_is() {
    let em = screen(20, 4, &lines(&["alpha 1", "alpha 2", "alpha 3"]));
    let mut search = Driven::find(em, "alpha", PLAIN);
    search.step(Toward::Older);
    let current = search.current();
    search.print(b"\r\nalpha 4\r\nalpha 5\r\nbeta\r\nbeta");
    assert_eq!(search.current(), current, "the same hit");
    assert_eq!(search.counted(), (5, Some(4), false));
    assert_eq!(search.revealed.len(), 2, "output reveals nothing");
}

fn many_lines(alpha: bool) -> Vec<u8> {
    let mut out = String::new();
    for i in 0..100 {
        if alpha && i % 2 == 0 {
            out.push_str(&format!("alpha {i}\r\n"));
        } else {
            out.push_str(&format!("line {i}\r\n"));
        }
    }
    out.into_bytes()
}

#[test]
fn eviction_chooses_the_same_next_newer_in_either_page_order() {
    for reverse in [false, true] {
        let em = screen(20, 4, &lines(&["alpha 0", "alpha 1", "x", "x", "x", "x"]));
        let mut search = Driven::find(em, "alpha", PLAIN);
        search.step(Toward::Older);
        assert_eq!(search.current(), Some(hit(0, 0, 5)));
        let revealed = search.revealed.len();
        let mut output = "\r\nx".repeat(1100);
        output.push_str("\r\nalpha 2\r\nalpha 3\r\nx");
        search.em.set_history_limit(10);
        let change = search.moved(output.as_bytes());
        search.take_with(change, reverse);
        search.drain();
        assert!(search.em.view().first() > LineNo(1), "evicted");
        let next = search.current().expect("a hit");
        let all = hits(&mut search.em, "alpha", PLAIN);
        assert_eq!(
            (next.line.0, next.start, next.end),
            all[0],
            "reverse order {reverse}"
        );
        assert_eq!(
            search.counted(),
            (2, Some(2), false),
            "reverse order {reverse}"
        );
        assert_eq!(search.revealed.len(), revealed, "eviction reveals nothing");
    }
}

#[test]
fn eviction_chooses_oldest_surviving_hit_across_buckets_in_either_order() {
    for reverse in [false, true] {
        let mut em = emulator(20, 4);
        em.set_history_limit(200);
        let text = (0..300)
            .map(|i| match i {
                100 | 150 | 250 | 290 => format!("alpha {i}"),
                _ => format!("x {i}"),
            })
            .collect::<Vec<_>>()
            .join("\r\n");
        feed(&mut em, text.as_bytes());
        em.close_frame();
        let mut search = Driven::find(em, "alpha", PLAIN);
        for _ in 0..3 {
            search.step(Toward::Older);
        }
        assert_eq!(search.current(), Some(hit(100, 0, 5)));
        assert_eq!(search.counted(), (4, Some(4), false));
        let revealed = search.revealed.len();
        let output = "\r\nx".repeat(20);
        let change = search.moved(output.as_bytes());
        search.take_with(change, reverse);
        search.drain();
        assert!(search.em.view().first() > LineNo(100), "evicted");
        let expected = raw_hits(&mut search.em, "alpha", PLAIN);
        assert_eq!(expected.len(), 3);
        assert_eq!(
            search.counted(),
            (3, Some(3), false),
            "reverse order {reverse}"
        );
        assert_eq!(search.current(), Some(expected[0]), "reverse {reverse}");
        assert_eq!(search.revealed.len(), revealed, "eviction reveals nothing");
    }
}

#[test]
fn a_bucket_that_loses_lines_is_read_again_only_when_it_had_hits() {
    for alphas in [0..0, 64..128] {
        let mut em = emulator(20, 4);
        em.set_history_limit(200);
        let text = (0..300)
            .map(|i| match i {
                290 => "alpha".to_string(),
                i if alphas.contains(&i) => "alpha".to_string(),
                _ => format!("x {i}"),
            })
            .collect::<Vec<_>>()
            .join("\r\n");
        feed(&mut em, text.as_bytes());
        em.close_frame();
        let mut search = Driven::find(em, "alpha", PLAIN);
        let change = search.moved("\r\nx".repeat(20).as_bytes());
        let first = search.em.view().first();
        assert!(first.0 > 64 && first.0 < 128, "in the second bucket: {first:?}");
        let again = change.pages.iter().any(|page| page.band == Band::Bucket(1));
        assert_eq!(again, !alphas.is_empty(), "{alphas:?}");
        search.take(change);
        search.drain();
        let left = raw_hits(&mut search.em, "alpha", PLAIN).len() as u32;
        assert_eq!(search.counted().0, left, "{alphas:?}");
    }
}

#[test]
fn eviction_falls_from_an_empty_bucket_to_the_oldest_zone_hit_in_either_order() {
    for reverse in [false, true] {
        let mut em = emulator(20, 4);
        em.set_history_limit(200);
        let text = (0..300)
            .map(|i| match i {
                100 | 290 => format!("alpha {i}"),
                _ => format!("x {i}"),
            })
            .collect::<Vec<_>>()
            .join("\r\n");
        feed(&mut em, text.as_bytes());
        em.close_frame();
        let mut search = Driven::find(em, "alpha", PLAIN);
        search.step(Toward::Older);
        assert_eq!(search.current(), Some(hit(100, 0, 5)));
        let output = "\r\nx".repeat(20);
        let change = search.moved(output.as_bytes());
        search.take_with(change, reverse);
        search.drain();
        assert!(search.em.view().first() > LineNo(100), "evicted");
        let expected = raw_hits(&mut search.em, "alpha", PLAIN);
        assert_eq!(expected.len(), 1);
        assert_eq!(
            search.counted(),
            (1, Some(1), false),
            "reverse order {reverse}"
        );
        assert_eq!(search.current(), Some(expected[0]), "reverse {reverse}");
    }
}

#[test]
fn eviction_with_a_fold_range_chooses_the_oldest_survivor_in_both_orders() {
    for zone_hit in [false, true] {
        for reverse in [false, true] {
            let mut em = emulator(20, 4);
            em.set_history_limit(200);
            let initial = [
                "alpha 0".to_string(),
                "line 1".to_string(),
                "line 2".to_string(),
                "line 3".to_string(),
            ]
            .join("\r\n");
            feed(&mut em, initial.as_bytes());
            em.close_frame();
            let mut search = Driven::find(em, "alpha", PLAIN);
            assert_eq!(search.current(), Some(hit(0, 0, 5)));
            assert_eq!(search.counted(), (1, Some(1), false));
            let revealed = search.revealed.len();
            let mut output = String::from("\r\n");
            for i in 4..300 {
                output.push_str(&match i {
                    150 => "alpha 150".to_string(),
                    290 if zone_hit => "alpha 290".to_string(),
                    _ => format!("line {i}"),
                });
                if i + 1 < 300 {
                    output.push_str("\r\n");
                }
            }
            let change = search.moved(output.as_bytes());
            assert_eq!(search.em.view().first(), LineNo(96));
            assert_eq!(bucket_base(History::of(&search.em).live), LineNo(256));
            search.take_with(change, reverse);
            search.drain();
            let expected = raw_hits(&mut search.em, "alpha", PLAIN);
            assert_eq!(expected.len(), if zone_hit { 2 } else { 1 });
            assert_eq!(
                search.counted(),
                (expected.len() as u32, Some(if zone_hit { 2 } else { 1 }), false),
                "zone_hit {zone_hit} reverse {reverse}"
            );
            assert_eq!(
                search.current(),
                Some(expected[0]),
                "zone_hit {zone_hit} reverse {reverse}"
            );
            assert_eq!(search.revealed.len(), revealed);
        }
    }
}

#[test]
fn longer_ed3_reprints_count_each_line_once_on_reachable_paths() {
    let old_text = (0..5000)
        .map(|i| format!("alpha {i}"))
        .collect::<Vec<_>>()
        .join("\r\n");
    let cases = [
        (true, 0usize, 5100usize, 4999u64, 4992u64, 5056u64),
        (true, 8, 5100, 4991, 4992, 5056),
        (false, 0, 5200, 4999, 4992, 5184),
    ];
    for (completed, older, new_count, current_line, old_edge, new_edge) in cases {
        let new_text = (0..new_count)
            .map(|i| format!("alpha {i}"))
            .collect::<Vec<_>>()
            .join("\r\n");
        for reverse in [false, true] {
            let mut em = emulator(20, 4);
            em.set_history_limit(100_000);
            feed(&mut em, old_text.as_bytes());
            em.close_frame();
            let mut search = if completed {
                let mut search = Driven::find(em, "alpha", PLAIN);
                for _ in 0..older {
                    search.step(Toward::Older);
                }
                search
            } else {
                let attempt = Attempt::default().next();
                let find = Finding::find(1, "alpha", PLAIN, attempt, History::of(&em));
                let mut search = Driven {
                    em,
                    finding: find.finding.clone(),
                    last: attempt,
                    revealed: Vec::new(),
                    pages_seen: 0,
                    max_page_hits: 0,
                };
                search.take(find);
                assert!(search.counted().2, "the first reading is still open");
                search
            };
            assert_eq!(
                raw_hits(&mut search.em, "alpha", PLAIN).len(),
                5000,
                "saved history before"
            );
            assert_eq!(search.current(), Some(hit(current_line, 0, 5)));
            let old = bucket_base(History::of(&search.em).live);
            assert_eq!(old, LineNo(old_edge));
            let revealed = search.revealed.len();
            let redraw = [REDRAW, new_text.as_bytes()].concat();
            let change = search.moved(&redraw);
            let new = bucket_base(History::of(&search.em).live);
            assert_eq!(new, LineNo(new_edge));
            search.take_with(change, reverse);
            search.drain();
            let expected = raw_hits(&mut search.em, "alpha", PLAIN);
            assert_eq!(expected.len(), new_count, "saved history after");
            let current = search.current().expect("the current hit");
            let index = expected
                .iter()
                .position(|hit| *hit == current)
                .expect("the current in the saved history");
            assert_eq!(current, hit(current_line, 0, 5));
            assert_eq!(
                search.counted(),
                (
                    new_count as u32,
                    Some((new_count as u64 - index as u64) as u32),
                    false
                ),
                "completed {completed} older {older} reverse {reverse}"
            );
            assert_eq!(search.revealed.len(), revealed);
            assert!(search.finding.chunk().is_none(), "the pass is over");
        }
    }
}

#[test]
fn a_first_hit_from_history_is_revealed_once() {
    let mut em = emulator(20, 4);
    em.set_history_limit(100_000);
    let text = (0..300)
        .map(|i| match i {
            10 => "alpha target".to_string(),
            _ => format!("line {i}"),
        })
        .collect::<Vec<_>>()
        .join("\r\n");
    feed(&mut em, text.as_bytes());
    em.close_frame();
    let mut search = Driven::find(em, "alpha", PLAIN);
    assert_eq!(search.current(), Some(hit(10, 0, 5)));
    assert_eq!(search.revealed, [hit(10, 0, 5)]);
    assert_eq!(search.counted(), (1, Some(1), false));
    search.print(b"\r\nalpha target");
    assert_eq!(search.current(), Some(hit(10, 0, 5)));
    assert_eq!(search.revealed, [hit(10, 0, 5)], "only the first reveals");
    assert_eq!(search.counted(), (2, Some(2), false));
}

#[test]
fn ordinary_output_between_chunks_after_a_wipe_keeps_the_pass_going() {
    let mut em = emulator(20, 4);
    em.set_history_limit(100_000);
    let text = (0..5000)
        .map(|i| format!("alpha old {i}"))
        .collect::<Vec<_>>()
        .join("\r\n");
    feed(&mut em, text.as_bytes());
    em.close_frame();
    let mut search = Driven::find(em, "alpha", PLAIN);
    let redraw = [REDRAW, text.as_bytes()].concat();
    let change = search.moved(&redraw);
    search.take(change);

    let (finding, chunk) = search.finding.chunk().expect("a chunk after the wipe");
    search.finding = finding;
    let scanned = chunk.read(&mut search.em);
    let change = search.moved(b"alpha new\r\nalpha new");
    search.take(change);
    let change = search
        .finding
        .scanned(chunk.attempt, &scanned)
        .expect("the chunk still belongs to the pass");
    search.take(change);
    search.drain();
    let expected = raw_hits(&mut search.em, "alpha", PLAIN);
    let current = search.current().expect("the kept current hit");
    let index = expected
        .iter()
        .position(|hit| *hit == current)
        .expect("a saved history hit");
    assert_eq!(
        search.counted(),
        (expected.len() as u32, Some((expected.len() - index) as u32), false)
    );
    search.step(Toward::Older);
    let older = index.checked_sub(1).expect("a newer output hit");
    assert_eq!(search.current(), Some(expected[older]));
    assert_eq!(search.counted().1, Some((expected.len() - older) as u32));
}

#[test]
fn ordinary_output_between_every_chunk_after_a_wipe_finishes() {
    let mut em = emulator(20, 4);
    em.set_history_limit(100_000);
    let text = (0..5000)
        .map(|i| format!("alpha old {i}"))
        .collect::<Vec<_>>()
        .join("\r\n");
    feed(&mut em, text.as_bytes());
    em.close_frame();
    let mut search = Driven::find(em, "alpha", PLAIN);
    let redraw = [REDRAW, text.as_bytes()].concat();
    let change = search.moved(&redraw);
    search.take(change);
    let mut chunks = 0;
    loop {
        let Some((finding, chunk)) = search.finding.chunk() else {
            break;
        };
        search.finding = finding;
        let scanned = chunk.read(&mut search.em);
        let change = search
            .finding
            .scanned(chunk.attempt, &scanned)
            .expect("its own chunk");
        search.take(change);
        chunks += 1;
        let change = search.moved(b"x\r\ny\r\nx");
        search.take(change);
        assert!(chunks < 10, "the pass restarts instead of ending");
    }
    assert!(chunks >= 2, "more than one chunk was read: {chunks}");
    let expected = raw_hits(&mut search.em, "alpha", PLAIN);
    let current = search.current().expect("the kept current hit");
    let index = expected
        .iter()
        .position(|hit| *hit == current)
        .expect("a saved history hit");
    assert_eq!(
        search.counted(),
        (expected.len() as u32, Some((expected.len() - index) as u32), false)
    );
}

#[test]
fn a_wipe_during_the_first_pass_leaves_it_scanning_and_reads_the_reprint() {
    let mut em = emulator(20, 4);
    em.set_history_limit(100_000);
    let text = (0..5000)
        .map(|i| format!("alpha old {i}"))
        .collect::<Vec<_>>()
        .join("\r\n");
    feed(&mut em, text.as_bytes());
    em.close_frame();
    let attempt = Attempt::default().next();
    let find = Finding::find(1, "alpha", PLAIN, attempt, History::of(&em));
    let mut search = Driven {
        em,
        finding: find.finding.clone(),
        last: attempt,
        revealed: Vec::new(),
        pages_seen: 0,
        max_page_hits: 0,
    };
    search.take(find);
    assert!(search.counted().2, "the first reading is not over");
    let (finding, chunk) = search.finding.chunk().expect("the first chunk");
    search.finding = finding;
    let stale = chunk.read(&mut search.em);
    let redraw = [REDRAW, text.as_bytes()].concat();
    let change = search.moved(&redraw);
    search.take(change);
    assert!(search.counted().2, "the reprint's first reading is scanning");
    assert_eq!(
        search.finding.scanned(chunk.attempt, &stale),
        None,
        "an old chunk does not finish the new reading"
    );
    search.drain();
    let expected = raw_hits(&mut search.em, "alpha", PLAIN);
    assert_eq!(
        search.counted(),
        (expected.len() as u32, Some(1), false)
    );
    assert_eq!(search.current(), expected.last().copied());
}

#[test]
fn a_chunk_read_before_an_eviction_keeps_none_of_the_lines_it_took() {
    let mut em = emulator(20, 4);
    feed(&mut em, vec!["alpha"; 1000].join("\r\n").as_bytes());
    em.close_frame();
    let attempt = Attempt::default().next();
    let find = Finding::find(1, "alpha", PLAIN, attempt, History::of(&em));
    let mut search = Driven {
        em,
        finding: find.finding.clone(),
        last: attempt,
        revealed: Vec::new(),
        pages_seen: 0,
        max_page_hits: 0,
    };
    search.take(find);
    let (finding, chunk) = search.finding.chunk().expect("the history chunk");
    search.finding = finding;
    let scanned = chunk.read(&mut search.em);
    let output = b"\r\nx".repeat(50);
    let moved = search.moved(&output);
    search.take(moved);
    assert!(search.em.view().first() > LineNo(40), "evicted");
    let change = search
        .finding
        .scanned(chunk.attempt, &scanned)
        .expect("its own chunk");
    search.take(change);
    search.drain();
    let expected = raw_hits(&mut search.em, "alpha", PLAIN);
    let current = search.current().expect("a remaining hit");
    let index = expected
        .iter()
        .position(|hit| *hit == current)
        .expect("a saved history hit");
    assert_eq!(
        search.counted(),
        (expected.len() as u32, Some((expected.len() - index) as u32), false)
    );
}

#[test]
fn a_chunk_read_before_lines_come_back_to_the_screen_keeps_none_of_them() {
    let mut em = emulator(20, 4);
    feed(&mut em, vec!["alpha"; 500].join("\r\n").as_bytes());
    em.close_frame();
    let attempt = Attempt::default().next();
    let find = Finding::find(1, "alpha", PLAIN, attempt, History::of(&em));
    let mut search = Driven {
        em,
        finding: find.finding.clone(),
        last: attempt,
        revealed: Vec::new(),
        pages_seen: 0,
        max_page_hits: 0,
    };
    search.take(find);
    let (finding, chunk) = search.finding.chunk().expect("the history chunk");
    search.finding = finding;
    let scanned = chunk.read(&mut search.em);
    search.em.resize(20, 100);
    let moved = search.moved(b"");
    search.take(moved);
    let change = search
        .finding
        .scanned(chunk.attempt, &scanned)
        .expect("its own chunk");
    search.take(change);
    search.drain();
    let expected = raw_hits(&mut search.em, "alpha", PLAIN);
    assert_eq!(
        search.counted(),
        (expected.len() as u32, Some(1), false)
    );
    assert_eq!(search.current(), expected.last().copied());
}

fn reprinted_search_with_history_current() -> (Driven, Hit) {
    let mut em = emulator(20, 4);
    em.set_history_limit(100_000);
    let text = (0..5000)
        .map(|i| format!("alpha old {i}"))
        .collect::<Vec<_>>()
        .join("\r\n");
    feed(&mut em, text.as_bytes());
    em.close_frame();
    let mut search = Driven::find(em, "alpha", PLAIN);
    for _ in 0..8 {
        search.step(Toward::Older);
    }
    let current = search.current().expect("a history hit");
    assert_eq!(current.line, LineNo(4991));
    let redraw = [REDRAW, text.as_bytes()].concat();
    let change = search.moved(&redraw);
    search.take(change);
    assert_eq!(search.current(), Some(current), "the reprint keeps it");
    (search, current)
}

#[test]
fn a_natural_pass_end_validates_the_current_once_without_revealing_it_again() {
    let (mut search, current) = reprinted_search_with_history_current();

    let revealed = search.revealed.len();
    let mut final_change = None;
    while let Some((finding, chunk)) = search.finding.chunk() {
        search.finding = finding;
        let scanned = chunk.read(&mut search.em);
        let change = search
            .finding
            .scanned(chunk.attempt, &scanned)
            .expect("its own chunk");
        if scanned.next.is_none() {
            final_change = Some(change);
            break;
        }
        assert_eq!(change.reveal, None);
        assert!(change.pages.is_empty());
        search.finding = change.finding;
    }
    let change = final_change.expect("the last chunk ends the pass");
    assert_eq!(change.reveal, None, "the end itself reveals nothing");
    assert_eq!(change.pages.len(), 1, "one validation page");
    assert_eq!(change.pages[0].band, Band::Bucket(bucket_of(current.line)));
    assert_eq!(change.pages[0].select, Select::AtOrAfter(current));
    search.take(change);
    assert_eq!(search.revealed.len(), revealed);
    let expected = raw_hits(&mut search.em, "alpha", PLAIN);
    let index = expected
        .iter()
        .position(|hit| *hit == current)
        .expect("the current hit survived");
    assert_eq!(
        search.counted(),
        (expected.len() as u32, Some((expected.len() - index) as u32), false)
    );
    assert!(!search.finding.awaiting_pages());
    assert!(search.finding.chunk().is_none());
}

#[test]
fn a_moved_pass_end_evicting_unread_lines_validates_the_current_once_without_revealing_it() {
    for reverse in [false, true] {
        let (mut search, _) = reprinted_search_with_history_current();
        let change = search.finding.step(Toward::Newer);
        search.take(change);
        let current = search.current().expect("a hit in the old zone");
        assert_eq!(current.line, LineNo(4992));

        let (finding, chunk) = search.finding.chunk().expect("a reprint chunk");
        search.finding = finding;
        let scanned = chunk.read(&mut search.em);
        assert!(scanned.next.is_some(), "more history is unread");
        let change = search
            .finding
            .scanned(chunk.attempt, &scanned)
            .expect("the reprint chunk");
        search.take(change);
        let unread_from = search
            .finding
            .chunk()
            .expect("unread tail remains")
            .1
            .from;

        feed(&mut search.em, "\r\nx".repeat(60).as_bytes());
        search.em.close_frame();
        search.em.set_history_limit(4032);
        search.em.close_frame();
        let history = History::of(&search.em);
        assert_eq!(history.first, LineNo(1024));
        assert_eq!(history.live, LineNo(5056));
        assert_eq!(bucket_base(history.live), LineNo(5056));
        assert!(
            unread_from < history.first,
            "the unread tail must be evicted: from {:?}, first {:?}",
            unread_from,
            history.first
        );
        let revealed = search.revealed.len();
        let attempt = search.last.next();
        search.last = attempt;
        let change = search.finding.moved(history, &[], attempt);
        assert_eq!(change.reveal, None);
        let matching: Vec<_> = change
            .pages
            .iter()
            .filter(|page| {
                page.band == Band::Bucket(bucket_of(current.line))
                    && page.select == Select::AtOrAfter(current)
            })
            .map(|page| (page.band, page.select, page.attempt))
            .collect();
        assert_eq!(
            matching.len(),
            1,
            "current {:?}, first {:?}, live {:?}, matching {:?}",
            current,
            history.first,
            history.live,
            matching
        );
        search.take_with(change, reverse);
        assert_eq!(search.revealed.len(), revealed);
        assert!(!search.finding.awaiting_pages());
        assert!(search.finding.chunk().is_none());
        let expected = raw_hits(&mut search.em, "alpha", PLAIN);
        let index = expected
            .iter()
            .position(|hit| *hit == current)
            .expect("the current hit survived");
        assert_eq!(search.current(), Some(current));
        assert_eq!(
            search.counted(),
            (expected.len() as u32, Some((expected.len() - index) as u32), false)
        );
    }
}

#[test]
fn a_partial_trim_in_the_current_bucket_with_a_moved_pass_end_asks_one_validate() {
    for reverse in [false, true] {
        let (mut search, current) = reprinted_search_with_history_current();
        let (finding, chunk) = search.finding.chunk().expect("a reprint chunk");
        search.finding = finding;
        let scanned = chunk.read(&mut search.em);
        assert!(scanned.next.is_some(), "more history is unread");
        let change = search
            .finding
            .scanned(chunk.attempt, &scanned)
            .expect("the reprint chunk");
        search.take(change);
        let unread_from = search
            .finding
            .chunk()
            .expect("unread tail remains")
            .1
            .from;

        search.em.set_history_limit(7);
        search.em.close_frame();
        let history = History::of(&search.em);
        assert_eq!(history.first, LineNo(4989));
        assert_eq!(history.live, LineNo(4996));
        assert_eq!(bucket_base(history.live), LineNo(4992));
        assert_eq!(bucket_of(current.line), bucket_of(history.first));
        assert!(!history.first.0.is_multiple_of(BUCKET));
        assert!(
            unread_from < history.first,
            "the unread tail must be evicted: from {:?}, first {:?}",
            unread_from,
            history.first
        );
        let revealed = search.revealed.len();
        let change = search.moved(b"");
        assert_eq!(change.reveal, None);
        let matching: Vec<_> = change
            .pages
            .iter()
            .filter(|page| {
                page.band == Band::Bucket(bucket_of(current.line))
                    && page.select == Select::AtOrAfter(current)
            })
            .map(|page| (page.band, page.select, page.attempt))
            .collect();
        assert_eq!(
            matching.len(),
            1,
            "current {:?}, first {:?}, live {:?}, matching {:?}",
            current,
            history.first,
            history.live,
            matching
        );
        search.take_with(change, reverse);
        assert_eq!(search.revealed.len(), revealed);
        assert!(!search.finding.awaiting_pages());
        assert!(search.finding.chunk().is_none());
        let expected = raw_hits(&mut search.em, "alpha", PLAIN);
        let index = expected
            .iter()
            .position(|hit| *hit == current)
            .expect("the current hit survived");
        assert_eq!(search.current(), Some(current));
        assert_eq!(
            search.counted(),
            (expected.len() as u32, Some((expected.len() - index) as u32), false)
        );
    }
}

#[test]
fn an_eviction_of_what_a_wipe_pass_had_left_ends_it() {
    let mut em = emulator(20, 4);
    let text = (0..200)
        .map(|i| format!("alpha {i}"))
        .collect::<Vec<_>>()
        .join("\r\n");
    feed(&mut em, text.as_bytes());
    em.close_frame();
    let mut search = Driven::find(em, "alpha", PLAIN);
    let redraw = [REDRAW, text.as_bytes()].concat();
    let change = search.moved(&redraw);
    search.take(change);
    assert!(search.finding.chunk().is_some(), "the wipe pass is open");
    search.print("\r\nx".repeat(1100).as_bytes());
    assert_eq!(search.finding.chunk(), None, "the pass is over");
    let expected = raw_hits(&mut search.em, "alpha", PLAIN);
    assert!(expected.is_empty());
    assert_eq!(search.counted(), (0, None, false));
}

#[test]
fn a_newer_step_during_the_first_pass_counts_a_cut_bucket_once() {
    let mut em = emulator(120, 4);
    em.set_history_limit(1_000_000);
    let line = format!("alpha {}", "x".repeat(12_000));
    let text = vec![line.as_str(); 100].join("\r\n");
    feed(&mut em, text.as_bytes());
    em.close_frame();
    let attempt = Attempt::default().next();
    let find = Finding::find(1, "alpha", PLAIN, attempt, History::of(&em));
    let mut search = Driven {
        em,
        finding: find.finding.clone(),
        last: attempt,
        revealed: Vec::new(),
        pages_seen: 0,
        max_page_hits: 0,
    };
    search.take(find);
    let (finding, chunk) = search.finding.chunk().expect("the first chunk");
    search.finding = finding;
    let scanned = chunk.read(&mut search.em);
    assert!(scanned.next.is_some(), "the text cap stops inside a bucket");
    let change = search
        .finding
        .scanned(chunk.attempt, &scanned)
        .expect("the first chunk");
    search.take(change);
    assert!(search.counted().2, "still reading the history");
    search.step(Toward::Newer);
    let expected = raw_hits(&mut search.em, "alpha", PLAIN);
    assert_eq!(expected.len(), 100);
    assert_eq!(
        search.counted(),
        (expected.len() as u32, Some(expected.len() as u32), false)
    );
    assert_eq!(search.current(), expected.first().copied());
}

#[test]
fn output_crossing_a_bucket_boundary_during_the_first_pass_counts_once() {
    let mut em = emulator(20, 4);
    em.set_history_limit(100_000);
    let text = (0..5000)
        .map(|i| format!("alpha old {i}"))
        .collect::<Vec<_>>()
        .join("\r\n");
    feed(&mut em, text.as_bytes());
    em.close_frame();
    let attempt = Attempt::default().next();
    let find = Finding::find(1, "alpha", PLAIN, attempt, History::of(&em));
    let mut search = Driven {
        em,
        finding: find.finding.clone(),
        last: attempt,
        revealed: Vec::new(),
        pages_seen: 0,
        max_page_hits: 0,
    };
    search.take(find);
    let (finding, chunk) = search.finding.chunk().expect("the first chunk");
    search.finding = finding;
    let scanned = chunk.read(&mut search.em);
    let change = search
        .finding
        .scanned(chunk.attempt, &scanned)
        .expect("the first chunk");
    search.take(change);
    assert!(search.counted().2, "still reading the history");
    let output = (0..80)
        .map(|i| format!("alpha new {i}"))
        .collect::<Vec<_>>()
        .join("\r\n");
    let moved = search.moved(output.as_bytes());
    search.take(moved);
    search.drain();
    let expected = raw_hits(&mut search.em, "alpha", PLAIN);
    let current = search.current().expect("the kept current hit");
    let index = expected
        .iter()
        .position(|hit| *hit == current)
        .expect("a saved history hit");
    assert_eq!(
        search.counted(),
        (expected.len() as u32, Some((expected.len() - index) as u32), false)
    );
}

#[test]
fn output_crossing_a_bucket_boundary_during_the_wipe_pass_counts_once() {
    let mut em = emulator(20, 4);
    em.set_history_limit(100_000);
    let text = (0..5000)
        .map(|i| format!("alpha old {i}"))
        .collect::<Vec<_>>()
        .join("\r\n");
    feed(&mut em, text.as_bytes());
    em.close_frame();
    let mut search = Driven::find(em, "alpha", PLAIN);
    let redraw = [REDRAW, text.as_bytes()].concat();
    let change = search.moved(&redraw);
    search.take(change);
    let (finding, chunk) = search.finding.chunk().expect("the reprint chunk");
    search.finding = finding;
    let scanned = chunk.read(&mut search.em);
    let change = search
        .finding
        .scanned(chunk.attempt, &scanned)
        .expect("the reprint chunk");
    search.take(change);
    let output = (0..80)
        .map(|i| format!("alpha new {i}"))
        .collect::<Vec<_>>()
        .join("\r\n");
    let moved = search.moved(output.as_bytes());
    search.take(moved);
    search.drain();
    let expected = raw_hits(&mut search.em, "alpha", PLAIN);
    let current = search.current().expect("the kept current hit");
    let index = expected
        .iter()
        .position(|hit| *hit == current)
        .expect("a saved history hit");
    assert_eq!(
        search.counted(),
        (expected.len() as u32, Some((expected.len() - index) as u32), false)
    );
}

#[test]
fn a_wipe_pass_chunk_before_lines_come_back_to_the_screen_keeps_none_of_them() {
    let mut em = emulator(20, 4);
    em.set_history_limit(100_000);
    let text = (0..5000)
        .map(|i| format!("alpha old {i}"))
        .collect::<Vec<_>>()
        .join("\r\n");
    feed(&mut em, text.as_bytes());
    em.close_frame();
    let mut search = Driven::find(em, "alpha", PLAIN);
    let redraw = [REDRAW, text.as_bytes()].concat();
    let change = search.moved(&redraw);
    search.take(change);
    let (finding, chunk) = search.finding.chunk().expect("the reprint chunk");
    search.finding = finding;
    let scanned = chunk.read(&mut search.em);
    let change = search
        .finding
        .scanned(chunk.attempt, &scanned)
        .expect("the reprint chunk");
    search.take(change);
    assert!(
        search.finding.chunk().is_some(),
        "the reprint is still being read"
    );
    search.em.resize(20, 200);
    let moved = search.moved(b"");
    search.take(moved);
    search.drain();
    let expected = raw_hits(&mut search.em, "alpha", PLAIN);
    let current = search.current().expect("the kept current hit");
    let index = expected
        .iter()
        .position(|hit| *hit == current)
        .expect("a saved history hit");
    assert_eq!(
        search.counted(),
        (expected.len() as u32, Some((expected.len() - index) as u32), false)
    );
}

#[test]
fn eviction_of_a_partial_bucket_during_a_wipe_pass_counts_once() {
    let mut em = emulator(20, 4);
    em.set_history_limit(100_000);
    let text = (0..5000)
        .map(|i| format!("alpha old {i}"))
        .collect::<Vec<_>>()
        .join("\r\n");
    feed(&mut em, text.as_bytes());
    em.close_frame();
    let mut search = Driven::find(em, "alpha", PLAIN);
    let redraw = [REDRAW, text.as_bytes()].concat();
    let change = search.moved(&redraw);
    search.take(change);
    let (finding, chunk) = search.finding.chunk().expect("the reprint chunk");
    search.finding = finding;
    let scanned = chunk.read(&mut search.em);
    let change = search
        .finding
        .scanned(chunk.attempt, &scanned)
        .expect("the reprint chunk");
    search.take(change);

    let rows = search.em.view().visible_start();
    search.em.set_history_limit(rows - 5);
    search.em.close_frame();
    assert_eq!(search.em.view().first(), LineNo(5));
    let moved = search
        .finding
        .moved(History::of(&search.em), &[], search.last.next());
    search.last = search.last.next();
    search.take(moved);
    search.drain();
    let expected = raw_hits(&mut search.em, "alpha", PLAIN);
    let current = search.current().expect("the kept current hit");
    let index = expected
        .iter()
        .position(|hit| *hit == current)
        .expect("a saved history hit");
    assert_eq!(
        search.counted(),
        (expected.len() as u32, Some((expected.len() - index) as u32), false)
    );
}

fn bucket_round_trip_late_chunk(search: &mut Driven, chunk: &Chunk, scanned: &Scanned) {
    let before = bucket_base(History::of(&search.em).live);
    search.em.resize(20, 100);
    let moved = search.moved(b"");
    search.take(moved);
    let smaller = bucket_base(History::of(&search.em).live);
    assert!(smaller < before, "the edge entered the lower bucket");
    search.em.resize(20, 4);
    let moved = search.moved(b"");
    search.take(moved);
    let returned = bucket_base(History::of(&search.em).live);
    assert_eq!(returned, before, "the edge returned to the same bucket");

    let change = search
        .finding
        .scanned(chunk.attempt, scanned)
        .expect("its own chunk");
    search.take(change);
    search.drain();
    let expected = raw_hits(&mut search.em, "alpha", PLAIN);
    assert_eq!(
        search.counted(),
        (expected.len() as u32, Some(1), false)
    );
    assert_eq!(search.current(), expected.last().copied());
}

#[test]
fn a_chunk_read_before_a_bucket_leaves_and_returns_counts_only_the_unread_lines() {
    let mut em = emulator(20, 4);
    feed(&mut em, vec!["alpha"; 500].join("\r\n").as_bytes());
    em.close_frame();
    let attempt = Attempt::default().next();
    let find = Finding::find(1, "alpha", PLAIN, attempt, History::of(&em));
    let mut search = Driven {
        em,
        finding: find.finding.clone(),
        last: attempt,
        revealed: Vec::new(),
        pages_seen: 0,
        max_page_hits: 0,
    };
    search.take(find);
    let (finding, chunk) = search.finding.chunk().expect("the history chunk");
    search.finding = finding;
    let scanned = chunk.read(&mut search.em);
    bucket_round_trip_late_chunk(&mut search, &chunk, &scanned);
}

#[test]
fn a_chunk_read_before_a_bucket_leaves_and_returns_after_a_wipe_counts_only_the_unread_lines() {
    let mut em = emulator(20, 4);
    em.set_history_limit(100_000);
    let text = (0..500)
        .map(|i| format!("alpha {i}"))
        .collect::<Vec<_>>()
        .join("\r\n");
    feed(&mut em, text.as_bytes());
    em.close_frame();
    let mut search = Driven::find(em, "alpha", PLAIN);
    let redraw = [REDRAW, text.as_bytes()].concat();
    let change = search.moved(&redraw);
    search.take(change);
    let (finding, chunk) = search.finding.chunk().expect("the wipe chunk");
    search.finding = finding;
    let scanned = chunk.read(&mut search.em);
    bucket_round_trip_late_chunk(&mut search, &chunk, &scanned);
}

#[test]
fn eviction_during_the_first_pass_counts_each_line_once() {
    let mut em = emulator(20, 4);
    em.set_history_limit(100_000);
    let text = vec!["alpha"; 5000].join("\r\n");
    feed(&mut em, text.as_bytes());
    em.close_frame();
    let attempt = Attempt::default().next();
    let find = Finding::find(1, "alpha", PLAIN, attempt, History::of(&em));
    let mut search = Driven {
        em,
        finding: find.finding.clone(),
        last: attempt,
        revealed: Vec::new(),
        pages_seen: 0,
        max_page_hits: 0,
    };
    search.take(find);
    let (finding, chunk) = search.finding.chunk().expect("the first chunk");
    search.finding = finding;
    let scanned = chunk.read(&mut search.em);
    let change = search
        .finding
        .scanned(chunk.attempt, &scanned)
        .expect("the first chunk");
    search.take(change);

    let rows = search.em.view().visible_start();
    search.em.set_history_limit(rows - 5);
    search.em.close_frame();
    assert_eq!(search.em.view().first(), LineNo(5));
    let moved = search
        .finding
        .moved(History::of(&search.em), &[], attempt.next());
    search.take(moved);
    search.drain();
    let expected = raw_hits(&mut search.em, "alpha", PLAIN).len() as u32;
    assert_eq!(search.counted(), (expected, Some(1), false));
}

#[test]
fn a_late_page_or_chunk_of_a_replaced_find_changes_nothing() {
    let mut em = emulator(20, 4);
    feed(&mut em, &many_lines(true));
    em.close_frame();
    let attempt = Attempt::default().next();
    let first = Finding::find(1, "alpha", PLAIN, attempt, History::of(&em));
    let page = first.pages[0].clone();
    let chunk = first.finding.chunk().expect("a chunk").1;
    let second = Finding::find(2, "beta", PLAIN, Attempt::default(), History::of(&em));
    let scanned = page.read(&mut em);
    assert_eq!(second.finding.page_scanned(&page, &scanned), None);
    let counts = chunk.read(&mut em);
    assert_eq!(second.finding.scanned(chunk.attempt, &counts), None);
}

#[test]
fn a_page_from_another_search_is_ignored_even_with_the_same_request_number() {
    let mut em = emulator(20, 4);
    feed(&mut em, &many_lines(true));
    em.close_frame();
    let first_attempt = Attempt::default().next();
    let first = Finding::find(1, "alpha", PLAIN, first_attempt, History::of(&em));
    let moved = first
        .finding
        .moved(History::of(&em), &[], first_attempt.next());
    let old_page = moved
        .pages
        .iter()
        .find(|page| page.band == Band::Zone { from: LineNo(64) })
        .expect("the old search's next page")
        .clone();
    let second_attempt = first_attempt.next();
    let second = Finding::find(2, "alpha", PLAIN, second_attempt, History::of(&em));
    let new_page = second.pages[0].clone();
    assert_eq!(old_page.attempt, new_page.attempt, "the numeric collision");
    assert_eq!(old_page.search, first_attempt);
    assert_eq!(new_page.search, second_attempt);
    let scanned = old_page.read(&mut em);
    assert_eq!(second.finding.page_scanned(&old_page, &scanned), None);
}

#[test]
fn late_chunk_and_page_after_moving_the_edge_change_nothing() {
    let mut em = emulator(20, 4);
    feed(&mut em, &many_lines(true));
    em.close_frame();
    let attempt = Attempt::default().next();
    let first = Finding::find(1, "alpha", PLAIN, attempt, History::of(&em));
    let page = first.pages[0].clone();
    let chunk = first.finding.chunk().expect("a chunk").1;
    feed(&mut em, b"\r\nalpha 3");
    em.close_frame();
    let moved = first
        .finding
        .moved(History::of(&em), &[], attempt.next());
    let scanned = page.read(&mut em);
    assert_eq!(moved.finding.page_scanned(&page, &scanned), None);
    let wiped_history = History {
        wipes: History::of(&em).wipes + 1,
        ..History::of(&em)
    };
    let wiped = first
        .finding
        .moved(wiped_history, &[], attempt.next().next());
    assert_eq!(wiped.finding.page_scanned(&page, &scanned), None);
    let counts = chunk.read(&mut em);
    assert_eq!(wiped.finding.scanned(chunk.attempt, &counts), None);
}

const REDRAW: &[u8] = b"\x1b[2J\x1b[H\x1b[3J";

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
fn fifty_wipes_and_reprints_keep_the_query_and_the_current_hit() {
    let em = screen(20, 6, &dialog(0));
    let mut search = Driven::find(em, "alpha", PLAIN);
    for _ in 0..3 {
        search.step(Toward::Older);
    }
    let current = search.current();
    let top = History::of(&search.em).live;
    assert!(current.is_some_and(|hit| hit.line < top), "in the history");
    let place = search.counted().1;
    for reprint in 1..=20 {
        search.print(&[REDRAW, &dialog(reprint)].concat());
        let count = hits(&mut search.em, "alpha", PLAIN).len() as u32;
        assert_eq!(search.current(), current, "reprint {reprint}");
        assert_eq!(
            search.counted(),
            (count, place, false),
            "reprint {reprint}"
        );
    }
}

#[test]
fn output_crossing_bucket_edges_folds_hits_and_keeps_the_current_one() {
    let mut em = emulator(20, 4);
    let mut text = String::new();
    for i in 0..100 {
        text.push_str(if i % 2 == 0 { "alpha old\r\n" } else { "x\r\n" });
    }
    feed(&mut em, text.as_bytes());
    em.close_frame();
    let mut search = Driven::find(em, "alpha", PLAIN);
    search.step(Toward::Older);
    let current = search.current().expect("a history hit");
    let before = search.counted().0;
    assert!(before > 0);
    let mut more = String::new();
    for i in 0..120 {
        more.push_str(if i % 2 == 0 { "alpha new\r\n" } else { "y\r\n" });
    }
    search.print(more.as_bytes());
    let expected = hits(&mut search.em, "alpha", PLAIN).len() as u32;
    assert_eq!(search.counted().0, expected);
    assert_eq!(search.current(), Some(current));
}

#[test]
fn a_dense_page_is_bounded_and_navigation_crosses_its_windows() {
    // 20 wrapped lines hold 8 000 hits in the live zone, more than WINDOW.
    let mut em = emulator(120, 4);
    let row = "x".repeat(400);
    let text = vec![row; 20].join("\r\n");
    feed(&mut em, text.as_bytes());
    em.close_frame();
    let expected = raw_hits(&mut em, "x", PLAIN);
    let total = expected.len();
    assert!(total > WINDOW, "{total} hits");
    let mut search = Driven::find(em, "x", PLAIN);
    assert_eq!(search.counted().0 as usize, total);
    assert_eq!(search.max_page_hits, WINDOW);
    assert_eq!(search.current(), Some(expected[total - 1]));
    assert_eq!(search.counted().1, Some(1));
    let mut index = total - 1;
    // Cross the newest window's older boundary with exact positions/places.
    for _ in 0..WINDOW {
        search.step(Toward::Older);
        index -= 1;
        assert_eq!(search.current(), Some(expected[index]));
        assert_eq!(search.counted().1, Some((total - index) as u32));
    }
    assert_eq!(index, total - WINDOW - 1);
    // Cross back with Newer through the full newest window to the newest.
    for _ in 0..WINDOW {
        search.step(Toward::Newer);
        index += 1;
        assert_eq!(search.current(), Some(expected[index]));
        assert_eq!(search.counted().1, Some((total - index) as u32));
    }
    assert_eq!(index, total - 1);
    assert!(search.max_page_hits <= WINDOW);
}

#[test]
fn a_single_very_long_line_is_paged_within_window() {
    let mut em = emulator(120, 4);
    let long = "x".repeat(6000);
    feed(&mut em, format!("{long}\r\n").as_bytes());
    em.close_frame();
    let needle = Needle::new("x", PLAIN).expect("query").expect("needle");
    let page = Page {
        search: Attempt::default(),
        attempt: Attempt::default(),
        needle,
        band: Band::Bucket(0),
        select: Select::Oldest,
    };
    let scanned = page.read(&mut em);
    assert!(scanned.total > WINDOW as u64, "{} hits", scanned.total);
    assert_eq!(scanned.hits.len(), WINDOW);
    assert_eq!(scanned.skip, 0);
}

#[test]
fn over_one_hundred_thousand_hits_navigate_both_ways_across_buckets() {
    let mut em = emulator(120, 40);
    em.set_history_limit(100_040);
    let n = 100_000usize;
    let mut chunk = String::with_capacity(1 << 20);
    for i in 0..n + 39 {
        if i == 0 {
            chunk.push_str("hit hit hit\r\n");
        } else {
            chunk.push_str(&format!("hit {i}\r\n"));
        }
        if chunk.len() >= 1 << 16 {
            feed(&mut em, chunk.as_bytes());
            chunk.clear();
        }
    }
    if !chunk.is_empty() {
        feed(&mut em, chunk.as_bytes());
    }
    em.close_frame();
    let expected = raw_hits(&mut em, "hit", PLAIN);
    let total = expected.len() as u32;
    assert_eq!(total as usize, n + 41); // line 0 has three hits; N+2 extra
    let mut search = Driven::find(em, "hit", PLAIN);
    assert_eq!(search.counted().0, total);
    assert!(!search.counted().2, "scanning finished");
    let newest = search.current().expect("newest");
    assert_eq!(newest, expected[total as usize - 1]);
    assert_eq!(search.counted().1, Some(1));

    // Older from newest walks every hit across the 100 000 boundary and
    // bucket boundaries, checking each exact cell and its place.
    let mut index = expected.len() - 1;
    for _ in 0..(total - 1) {
        search.step(Toward::Older);
        index -= 1;
        assert_eq!(search.current(), Some(expected[index]));
        assert_eq!(search.counted().1, Some((total as usize - index) as u32));
    }
    assert_eq!(index, 0);
    assert_eq!(search.current(), Some(hit(0, 0, 3)));
    assert_eq!(search.revealed.len(), 1 + (total - 1) as usize);

    // Newer walks back across the whole 100 000 to the newest hit, checking
    // both directions and every place.
    for _ in 0..(total - 1) {
        search.step(Toward::Newer);
        index += 1;
        assert_eq!(search.current(), Some(expected[index]));
        assert_eq!(search.counted().1, Some((total as usize - index) as u32));
    }
    assert_eq!(index, expected.len() - 1);
    assert_eq!(search.counted().1, Some(1));
    // Wraps in both directions.
    search.step(Toward::Newer);
    assert_eq!(search.current(), Some(hit(0, 0, 3)));
    assert_eq!(search.counted().1, Some(total));
    search.step(Toward::Older);
    assert_eq!(search.current(), Some(newest));
    assert_eq!(search.counted().1, Some(1));
    assert!(newest.line >= LineNo(n as u64));
    assert!(search.max_page_hits <= WINDOW);
}

#[test]
fn a_line_is_matched_as_it_reads_an_empty_cell_a_space_and_no_blanks_at_its_end() {
    let mut em = screen(20, 4, b"a\x1b[2Cb   \r\nnext");
    assert_eq!(hits(&mut em, "a  b", PLAIN), [(0, 0, 4)]);
    assert_eq!(hits(&mut em, "b$", REGEX), [(0, 3, 4)]);
    assert_eq!(hits(&mut em, " ", PLAIN), [(0, 1, 2), (0, 2, 3)]);
}

#[test]
fn shown_tints_the_visible_lines_and_marks_the_current_hit() {
    let em = screen(20, 4, &lines(&["alpha 1", "alpha 2", "alpha 3"]));
    let mut search = Driven::find(em, "alpha", PLAIN);
    search.step(Toward::Older);
    let found = search.finding.found();
    let point = |line, col| TextPoint {
        line: LineNo(line),
        col,
    };
    let hits = found.shown(&mut search.em, point(1, 0)..point(2, 20));
    let kinds: Vec<(u64, HighlightKind)> = found
        .tinted(&hits)
        .into_iter()
        .map(|highlight| (highlight.start.line.0, highlight.kind))
        .collect();
    assert_eq!(
        kinds,
        [(1, HighlightKind::FoundCurrent), (2, HighlightKind::Found)]
    );
}

/// Line 0's `file` is its cells 4 to 8, and the one in `files` 14 to 18: over
/// the ends of the rows of a view 5 wide.
const FILES: [&str; 2] = ["one file, two files", "file"];

fn needle(query: &str, options: SearchOptions) -> Needle {
    Needle::new(query, options)
        .expect("a query")
        .expect("a needle")
}

fn at(line: u64, col: u32) -> TextPoint {
    TextPoint {
        line: LineNo(line),
        col,
    }
}

/// `tints` searched on to `end`, every record in memory.
fn search_to(tints: &mut Tints, em: &mut VtEmulator, end: TextPoint) {
    assert_eq!(tints.search(em, end, |_| false), Ok(()));
}

#[test]
fn tints_have_a_hit_over_the_edge_of_what_shows_whole_and_once() {
    let mut em = screen(5, 4, &lines(&FILES));
    let file = needle("file", PLAIN);
    // What shows starts inside the first hit, and nothing is known of it.
    let mut tints = Tints::new(file.clone(), at(0, 5));
    search_to(&mut tints, &mut em, at(0, 10));
    assert_eq!(tints.hits(), [hit(0, 4, 8)]);
    // More of the same line shows, to inside its second hit, then the rest.
    search_to(&mut tints, &mut em, at(0, 15));
    assert_eq!(tints.hits(), [hit(0, 4, 8), hit(0, 14, 18)]);
    search_to(&mut tints, &mut em, at(2, 0));
    let all = [hit(0, 4, 8), hit(0, 14, 18), hit(1, 0, 4)];
    assert_eq!(tints.hits(), all);

    // The next frame starts inside a hit, right where the known text ends.
    let mut tints = Tints::new(file.clone(), at(0, 0));
    search_to(&mut tints, &mut em, at(0, 5));
    assert_eq!(tints.hits(), [hit(0, 4, 8)]);
    assert!(tints.leads(&file, at(0, 5)), "it goes on from there");
    search_to(&mut tints, &mut em, at(0, 10));
    tints.cut(&(at(0, 5)..at(0, 10)));
    assert_eq!(tints.hits(), [hit(0, 4, 8)]);
}

#[test]
fn tints_of_other_options_are_not_gone_on_with() {
    let mut em = screen(5, 4, &lines(&FILES));
    let text = at(0, 5)..at(1, 0);
    let (plain, word) = (needle("file", PLAIN), needle("file", WORD));
    let mut known = Tints::new(plain.clone(), text.start);
    search_to(&mut known, &mut em, text.end);
    assert_eq!(known.hits(), [hit(0, 4, 8), hit(0, 14, 18)]);
    assert!(known.covers(&plain, &text));
    assert!(!known.leads(&word, text.start), "another search's");
    // `files` is no whole word `file`.
    let mut tints = Tints::new(word, text.start);
    search_to(&mut tints, &mut em, text.end);
    assert_eq!(tints.hits(), [hit(0, 4, 8)]);
}

#[test]
fn a_revealed_row_stands_five_rows_inside_the_view_or_the_view_stays() {
    assert_eq!(reveal(105, 100, 20), 100);
    assert_eq!(reveal(114, 100, 20), 100);
    assert_eq!(reveal(104, 100, 20), 90);
    assert_eq!(reveal(115, 100, 20), 110);
    assert_eq!(reveal(10, 50, 3), 9);
    assert_eq!(reveal(51, 50, 3), 50);
}
