//! What an agent used inside the window of one of its limits, step by step.
//!
//! A window begins at any instant, and the ledger tells a quarter hour as a
//! whole. So of the one it begins in, THE CALLS FROM BEFORE IT ARE TAKEN OFF:
//! of each session and model, all its buckets of that quarter hour together
//! less its calls from before the window. Not bucket by bucket, for a call
//! does not say in which one it was booked.
//!
//! What a running total booked has no instant of its own, nor has a call that
//! names no model: they stay in. Where the calls cannot be had, the whole
//! quarter hour counts.

use std::collections::{BTreeMap, BTreeSet};

use keepdeck_calendar::{Hour, Zone};

use super::ask::{Question, Step, Window, WindowStep};
use super::spans::Span;
use super::sums::Entry;
use super::timeline::{filled, Begun};
use crate::domain::bucket::{Slot, BUCKET_MS};
use crate::domain::ledger::Session;
use crate::domain::model::{Classes, TokenCounts};
use crate::domain::snapshot::Snapshot;

const DAY_MS: i64 = 24 * 60 * 60 * 1000;

impl Window {
    /// What of it is told at `now`; it ends before it begins while it is
    /// still to come.
    pub fn so_far(&self, now: i64) -> Span {
        Span { from: self.from, to: self.to.min(now) }
    }

    pub fn step(&self) -> Step {
        if self.to - self.from >= 2 * DAY_MS {
            Step::Day
        } else {
            Step::Hour
        }
    }
}

/// What one session used on one model in the quarter hour a window begins in.
#[derive(Clone, Debug, PartialEq)]
pub struct Cut {
    window: Window,
    pub session: Session,
    /// As it was booked.
    pub model: String,
    /// When the quarter hour begins, unix ms.
    pub quarter: i64,
    /// All of it.
    whole: Classes<f64>,
    /// Of the buckets that reach into the window: these are its rows.
    counted: Classes<f64>,
}

impl Cut {
    /// The window's beginning: its calls from before then are wanted.
    pub fn before(&self) -> i64 {
        self.window.from
    }

    /// What is counted and was used before the window, by its `earlier`
    /// calls.
    fn over(&self, earlier: &[TokenCounts]) -> Classes<f64> {
        let add = |held: f64, more: f64| held + more;
        let earlier = earlier.iter().fold(Classes::default(), |sum: Classes<f64>, call| sum.with(Classes::from(call), add));
        let left = self.whole.with(earlier, |whole, earlier| (whole - earlier).max(0.0));
        self.counted.with(left, |counted, left| (counted - left).max(0.0))
    }
}

/// Where the windows `questions` ask about begin inside a quarter hour that
/// counts for them: there the calls from before them are to be known. A window
/// asked about twice is cut once, for what is taken off stands for both.
pub fn cuts(snapshot: &Snapshot, questions: &[Question], now: i64) -> Vec<Cut> {
    let windows = questions.iter().filter_map(|question| match question {
        Question::Window(window) => Some(window),
        _ => None,
    });
    windows.collect::<BTreeSet<_>>().into_iter().flat_map(|window| cuts_of(snapshot, window, now)).collect()
}

fn cuts_of(snapshot: &Snapshot, window: &Window, now: i64) -> Vec<Cut> {
    let quarter = window.from.div_euclid(BUCKET_MS as i64);
    let first = |quarter| Slot { quarter, model: String::new(), mode: String::new(), tier: 0 };
    let so_far = window.so_far(now);
    let add = |held: f64, more: f64| held + more;
    let mut cuts = Vec::new();
    for (session, spent) in snapshot.contents.sessions.iter().filter(|(session, _)| session.agent == window.agent) {
        // Each model's cut, and whether some of what counts may be older than
        // the window.
        let mut models: BTreeMap<&str, (Cut, bool)> = BTreeMap::new();
        for (slot, bucket) in spent.buckets.range(first(quarter)..first(quarter + 1)) {
            let (cut, is_cut) = models.entry(&slot.model).or_insert_with(|| {
                let (whole, counted) = (Classes::default(), Classes::default());
                let quarter = quarter * BUCKET_MS as i64;
                (Cut { window: window.clone(), session: session.clone(), model: slot.model.clone(), quarter, whole, counted }, false)
            });
            let tokens = Classes::from(&bucket.tokens);
            cut.whole = cut.whole.with(tokens, add);
            if so_far.holds(bucket.last_at as i64) {
                cut.counted = cut.counted.with(tokens, add);
                *is_cut |= bucket.first_at < window.from as f64;
            }
        }
        cuts.extend(models.into_values().filter(|(_, is_cut)| *is_cut).map(|(cut, _)| cut));
    }
    cuts
}

/// What the rows count for each window and was used before it. Of a window
/// it does not name, nothing is known to be.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Overcounted(BTreeMap<Window, Classes<f64>>);

impl Overcounted {
    /// `earlier` are the calls of each of `cuts` from before its window.
    pub fn of(cuts: &[Cut], earlier: &[Vec<TokenCounts>]) -> Overcounted {
        let mut over: BTreeMap<Window, Classes<f64>> = BTreeMap::new();
        for (cut, earlier) in cuts.iter().zip(earlier) {
            let held = over.entry(cut.window.clone()).or_default();
            *held = held.with(cut.over(earlier), |held, more| held + more);
        }
        Overcounted(over)
    }
}

/// `window` step by step as far as it has come at `now`, a quiet step too.
/// `entries` are the rows of its agent in that time. None past the years the
/// calendar covers.
pub fn steps<'a>(window: &Window, now: i64, entries: impl Iterator<Item = &'a Entry>, over: &Overcounted, zone: &Zone) -> Option<Vec<WindowStep>> {
    let so_far = window.so_far(now);
    if so_far.to < so_far.from {
        return Some(Vec::new());
    }
    let step = window.step();
    let told = |begun: Begun| {
        let ends = match step {
            Step::Day => begun.day.plus(1)?.begins(zone)?,
            Step::Hour => Hour::after(begun.from, zone)?,
        };
        Some(WindowStep {
            from: begun.from.max(window.from),
            to: ends.min(window.to),
            tokens: begun.whole.tokens(),
            cache_reads: begun.whole.cache_reads(),
        })
    };
    let mut steps = filled(step, so_far, entries, zone)?.into_iter().map(told).collect::<Option<Vec<_>>>()?;
    // The quarter hour it begins in lies in one hour, and one day.
    if let (Some(first), Some(over)) = (steps.first_mut(), over.0.get(window)) {
        first.tokens = (first.tokens - over.without_reads()).max(0.0);
        first.cache_reads = (first.cache_reads - over.cache_reads).max(0.0);
    }
    Some(steps)
}

#[cfg(test)]
mod tests {
    use super::super::answer::{answer, Beside};
    use super::super::ask::{Found, Reply};
    use super::super::state::Figures;
    use super::*;
    use crate::domain::booking::Kept;
    use crate::domain::ledger::disk::{call, session, total, Disk, Remembered, DAY, MADE, MINUTE};
    use crate::domain::model::{CallTokens, UsageCall};
    use keepdeck_calendar::{Clock, Day};

    const HOUR: f64 = 60.0 * MINUTE;

    fn utc() -> Zone {
        Zone::named("UTC").unwrap()
    }

    /// On the day after the store was made.
    fn at(hour: u8, minute: u8) -> f64 {
        MADE + DAY + f64::from(hour) * HOUR + f64::from(minute) * MINUTE
    }

    fn window(from: f64, to: f64) -> Window {
        Window { agent: "claude".into(), from: from as i64, to: to as i64 }
    }

    /// The calls the disk remembers from before each cut's window.
    fn earlier(disk: &Disk, cuts: &[Cut]) -> Vec<Vec<TokenCounts>> {
        let is_wanted = |cut: &Cut, call: &Remembered| {
            let is_its = call.session == cut.session && call.model.as_ref() == Some(&cut.model);
            is_its && call.at >= cut.quarter as f64 && call.at < cut.before() as f64
        };
        let tokens = |call: &Remembered| match &call.tokens {
            Kept::Whole(tokens) => tokens.clone(),
            Kept::Unreadable => panic!("it was written here"),
        };
        cuts.iter().map(|cut| disk.calls.values().filter(|call| is_wanted(cut, call)).map(tokens).collect()).collect()
    }

    fn asked(disk: &Disk, window: Window, now: f64, zone: &Zone) -> Reply {
        let snapshot = Snapshot::of(disk.contents(), now);
        let questions = [Question::Window(window)];
        let cuts = cuts(&snapshot, &questions, now as i64);
        let over = Overcounted::of(&cuts, &earlier(disk, &cuts));
        answer(&Figures::of(&snapshot), &questions, &Beside { over, ..Beside::default() }, now as i64, zone).unwrap()
    }

    fn told(disk: &Disk, window: Window, now: f64, zone: &Zone) -> Vec<WindowStep> {
        match asked(disk, window, now, zone).answers.remove(0).found {
            Found::Window { steps, .. } => steps,
            other => panic!("{other:?}"),
        }
    }

    /// The tokens told of a window from then on that is not over.
    fn from(disk: &Disk, from: f64) -> f64 {
        told(disk, window(from, from + 5.0 * HOUR), at(14, 0), &utc()).iter().map(|step| step.tokens).sum()
    }

    #[test]
    fn the_calls_from_before_the_window_do_not_count_and_one_at_its_start_does() {
        let mut disk = Disk::default();
        disk.book("s", at(13, 10), vec![call("a", at(13, 5), 100.0), call("b", at(13, 10), 10.0), call("c", at(13, 40), 1.0)]);
        assert_eq!([from(&disk, at(13, 5)), from(&disk, at(13, 7)), from(&disk, at(13, 10)), from(&disk, at(13, 11))], [111.0, 11.0, 11.0, 1.0]);
        assert_eq!(from(&disk, at(13, 0)), 111.0, "with a quarter hour nothing is cut");
        let snapshot = Snapshot::of(disk.contents(), at(14, 0));
        let cut = |from| cuts(&snapshot, &[Question::Window(window(from, at(18, 0)))], at(14, 0) as i64).len();
        assert_eq!([cut(at(13, 0)), cut(at(13, 5)), cut(at(13, 7)), cut(at(13, 11))], [0, 0, 1, 0], "calls are read only where they matter");
    }

    #[test]
    fn what_was_read_from_the_cache_is_taken_off_and_told_apart() {
        let mut disk = Disk::default();
        let of = |id: &str, minute, input, cache_read| UsageCall { tokens: CallTokens { input, cache_read, ..CallTokens::default() }, ..call(id, at(13, minute), 0.0) };
        disk.book("s", at(13, 10), vec![of("a", 5, 1.0, 100.0), of("b", 10, 2.0, 200.0)]);
        let steps = told(&disk, window(at(13, 7), at(18, 0)), at(13, 30), &utc());
        assert_eq!(steps, [WindowStep { from: at(13, 7) as i64, to: at(14, 0) as i64, tokens: 2.0, cache_reads: 200.0 }]);
    }

    #[test]
    fn what_only_a_total_showed_stays_in_and_nothing_goes_below_zero() {
        let mut disk = Disk::default();
        let began = at(13, 1);
        disk.book("s", at(13, 11), vec![call("a", at(13, 5), 100.0), call("b", at(13, 10), 10.0), total(at(13, 11), began, 150.0)]);
        assert_eq!(disk.output("s"), 150.0);
        assert_eq!(from(&disk, at(13, 7)), 50.0);
        // A double count was taken out of it since: less is there than its
        // calls had.
        for bucket in disk.buckets.values_mut() {
            bucket.tokens.output = Some(60.0);
        }
        assert_eq!(from(&disk, at(13, 7)), 0.0);
    }

    #[test]
    fn a_window_asked_about_twice_is_cut_once() {
        let mut disk = Disk::default();
        disk.book("s", at(13, 10), vec![call("a", at(13, 5), 100.0), call("b", at(13, 10), 10.0), call("c", at(13, 12), 90.0)]);
        let snapshot = Snapshot::of(disk.contents(), at(14, 0));
        let [one, later] = [at(13, 7), at(13, 11)].map(|from| Question::Window(window(from, at(18, 0))));
        let questions = [one.clone(), later, one];
        let cuts = cuts(&snapshot, &questions, at(14, 0) as i64);
        let over = Overcounted::of(&cuts, &earlier(&disk, &cuts));
        let reply = answer(&Figures::of(&snapshot), &questions, &Beside { over, ..Beside::default() }, at(14, 0) as i64, &utc()).unwrap();
        let tokens = |found: &Found| match found {
            Found::Window { steps, .. } => steps.iter().map(|step| step.tokens).sum::<f64>(),
            other => panic!("{other:?}"),
        };
        assert_eq!(reply.answers.iter().map(|answer| tokens(&answer.found)).collect::<Vec<_>>(), [100.0, 90.0, 100.0]);
    }

    fn fast(call: UsageCall) -> UsageCall {
        UsageCall { mode: Some("fast".into()), ..call }
    }

    #[test]
    fn a_model_used_in_two_modes_is_cut_as_one() {
        let mut disk = Disk::default();
        let calls = vec![call("a", at(13, 5), 100.0), fast(call("b", at(13, 6), 30.0)), call("c", at(13, 10), 7.0), fast(call("d", at(13, 11), 5.0))];
        disk.book("s", at(13, 11), calls);
        assert_eq!(disk.buckets.len(), 2);
        assert_eq!(from(&disk, at(13, 7)), 12.0);
    }

    #[test]
    fn a_bucket_that_ended_before_the_window_brings_nothing_in() {
        let mut disk = Disk::default();
        // All that is slow is older, a total's amount among it.
        let slow = vec![call("a", at(13, 4), 100.0), total(at(13, 5), at(13, 1), 140.0)];
        disk.book("s", at(13, 5), slow);
        disk.book("s", at(13, 11), vec![fast(call("b", at(13, 6), 30.0)), fast(call("c", at(13, 11), 5.0))]);
        assert_eq!((disk.output("s"), disk.buckets.len()), (175.0, 2));
        assert_eq!(from(&disk, at(13, 7)), 35.0, "never more than what reaches into it");
        assert_eq!(from(&disk, at(13, 12)), 0.0);
    }

    #[test]
    fn a_call_of_one_model_never_lowers_another() {
        let mut disk = Disk::default();
        let sonnet = |id: &str, minute, output| UsageCall { model: "sonnet".into(), ..call(id, at(13, minute), output) };
        disk.book("s", at(13, 11), vec![call("a", at(13, 5), 1.0), call("b", at(13, 10), 2.0), sonnet("c", 4, 100.0), sonnet("d", 11, 4.0)]);
        // As if the first had been booked for less than it is remembered with.
        for (_, bucket) in disk.buckets.iter_mut().filter(|((_, slot), _)| slot.model.ends_with("sonnet")) {
            bucket.tokens.output = Some(10.0);
        }
        assert_eq!(from(&disk, at(13, 7)), 2.0);
    }

    #[test]
    fn a_call_that_names_no_model_stays_in() {
        let mut disk = Disk::default();
        disk.book("s", at(13, 10), vec![call("a", at(13, 5), 100.0), call("b", at(13, 6), 20.0), call("c", at(13, 10), 3.0)]);
        let unnamed = disk.calls.values_mut().find(|call| call.at == at(13, 5)).unwrap();
        unnamed.model = None;
        assert_eq!(from(&disk, at(13, 7)), 103.0);
    }

    #[test]
    fn only_its_agent_counts() {
        let mut disk = Disk::default();
        disk.book("s", at(13, 10), vec![call("a", at(13, 10), 5.0)]);
        let codex = Window { agent: "codex".into(), ..window(at(13, 7), at(18, 0)) };
        let reply = asked(&disk, codex.clone(), at(13, 30), &utc());
        assert!(!reply.answers[0].used);
        assert_eq!(told(&disk, codex, at(13, 30), &utc())[0].tokens, 0.0);
    }

    #[test]
    fn what_another_agent_used_before_the_window_is_not_taken_off() {
        let mut disk = Disk::default();
        disk.book("s", at(13, 10), vec![call("a", at(13, 5), 100.0), call("b", at(13, 10), 10.0)]);
        disk.book("other", at(13, 10), vec![call("c", at(13, 5), 4.0), call("d", at(13, 10), 2.0)]);
        let codex = Session { agent: "codex".into(), ..session("other") };
        disk.buckets = std::mem::take(&mut disk.buckets).into_iter().map(|((of, slot), bucket)| ((if of == session("other") { codex.clone() } else { of }, slot), bucket)).collect();
        disk.calls.values_mut().filter(|call| call.session == session("other")).for_each(|call| call.session = codex.clone());
        disk.seen.insert(codex, MADE);
        assert_eq!(from(&disk, at(13, 7)), 10.0);
        let of_codex = Window { agent: "codex".into(), ..window(at(13, 7), at(18, 0)) };
        assert_eq!(told(&disk, of_codex, at(13, 30), &utc())[0].tokens, 2.0);
    }

    #[test]
    fn its_steps_are_hours_and_of_two_days_or_more_days_all_of_them_inside_it() {
        let disk = Disk::default();
        let bounds = |to: f64, now: f64| {
            let steps = told(&disk, window(at(13, 7), to), now, &utc());
            steps.iter().map(|step| ((step.from as f64 - at(0, 0)) / MINUTE, (step.to as f64 - at(0, 0)) / MINUTE)).collect::<Vec<_>>()
        };
        let hour = |hour: u16, minute: u16| f64::from(hour * 60 + minute);
        assert_eq!(bounds(at(15, 30), at(14, 20)), [(hour(13, 7), hour(14, 0)), (hour(14, 0), hour(15, 0))], "the one that is running is told whole");
        assert_eq!(bounds(at(14, 30), at(14, 20)).last(), Some(&(hour(14, 0), hour(14, 30))));
        let two_days = at(13, 7) + 2.0 * DAY;
        assert_eq!(bounds(two_days, at(20, 0) + DAY), [(hour(13, 7), hour(24, 0)), (hour(24, 0), hour(48, 0))]);
        assert_eq!(bounds(two_days - MINUTE, at(14, 20)).len(), 2, "hours again");
        assert_eq!(bounds(at(18, 0), at(13, 6)), [], "it has not begun");
        let step = |to: f64| match asked(&disk, window(at(13, 7), to), at(13, 6), &utc()).answers.remove(0).found {
            Found::Window { step, .. } => step,
            other => panic!("{other:?}"),
        };
        assert_eq!([two_days, two_days - MINUTE].map(step), [Step::Day, Step::Hour], "told before it has begun too");
    }

    #[test]
    fn an_hour_the_clock_shows_twice_is_two_steps() {
        let berlin = Zone::named("Europe/Berlin").unwrap();
        let one = Day::new(2026, 10, 25).unwrap().at(Clock::new(1, 0).unwrap(), &berlin).unwrap() as f64;
        let mut disk = Disk::default();
        disk.book("s", one + HOUR, vec![call("a", one + HOUR + MINUTE, 1.0), call("b", one + 2.0 * HOUR + MINUTE, 2.0)]);
        let steps = told(&disk, window(one, one + 5.0 * HOUR), one + 2.5 * HOUR, &berlin);
        assert_eq!(steps.iter().map(|step| (step.to - step.from, step.tokens)).collect::<Vec<_>>(), [(HOUR as i64, 0.0), (HOUR as i64, 1.0), (HOUR as i64, 2.0)]);
    }

    #[test]
    fn it_holds_until_the_next_step_or_the_next_row() {
        let mut disk = Disk::default();
        let until = |disk: &Disk, from: f64, to: f64, now: f64| asked(disk, window(from, to), now, &utc()).holds_until as f64;
        assert_eq!(until(&disk, at(13, 7), at(18, 0), at(14, 20)), at(15, 0));
        assert_eq!(until(&disk, at(13, 7), at(13, 7) + 7.0 * DAY, at(14, 20)), at(0, 0) + DAY);
        assert_eq!(until(&disk, at(14, 25), at(18, 0), at(14, 20)), at(14, 25), "it begins");
        disk.book("s", at(14, 20), vec![call("ahead", at(14, 40), 1.0)]);
        assert_eq!(until(&disk, at(13, 7), at(18, 0), at(14, 20)), at(14, 40));
    }
}
