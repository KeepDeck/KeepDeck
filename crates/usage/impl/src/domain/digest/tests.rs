use super::*;
use crate::domain::figures::answer::answer;
use crate::domain::figures::ask::{Found, GroupOf};
use crate::domain::figures::state::fixtures::figures;
use crate::domain::figures::state::Figures;
use crate::domain::figures::sums::fixtures::{entry, tokens, unpriced};
use crate::domain::figures::sums::Entry;
use crate::domain::figures::window::Overcounted;
use keepdeck_calendar::Clock as Hands;
use keepdeck_fsm::Work;

const SECOND: i64 = 1_000;
const MINUTE: i64 = 60 * SECOND;

fn utc() -> Zone {
    Zone::named("UTC").unwrap()
}

/// In December 2026; the 21st is a Monday, and the 14th the one before.
fn day(day: i8) -> Day {
    Day::new(2026, 12, day).unwrap()
}

fn at(on: i8, hour: i8, minute: i8) -> i64 {
    day(on).at(Hands::new(hour, minute).unwrap(), &utc()).unwrap()
}

/// A row that cost a dollar for a thousand tokens.
fn used(at: i64, count: f64) -> Entry {
    entry(at, "s", tokens(count, 0.0, 0.0, 0.0))
}

fn filed(week: i8) -> Filed {
    Filed { week: day(week), beside: Map::new() }
}

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Shows,
    Refuses,
    SaysNothing,
}

/// The machine beside a clock, a disk, a ledger and a page.
struct Run {
    state: State,
    now: i64,
    file: Read<Filed>,
    writable: bool,
    keeps: bool,
    kept: Vec<&'static str>,
    rows: Vec<Entry>,
    held_back: u64,
    delayed: bool,
    /// The ledger can be asked.
    answers: bool,
    /// Booked while the next digest is being made; nothing is late then.
    meanwhile: Option<Entry>,
    page: Page,
    /// Handed over already: the runtime does each once.
    done: Vec<Effect>,
    timers: Vec<(Duration, Event, i64)>,
    told: Vec<Digest>,
    made: usize,
    asks: usize,
}

impl Run {
    /// With usage of the last two weeks.
    fn at(now: i64, file: Read<Filed>) -> Run {
        Run {
            state: State::started(),
            now,
            file,
            writable: true,
            keeps: true,
            kept: Vec::new(),
            rows: vec![used(at(9, 10, 0), 1_000.0), used(at(16, 10, 0), 3_000.0)],
            held_back: 0,
            delayed: false,
            answers: true,
            meanwhile: None,
            page: Page::Shows,
            done: Vec::new(),
            timers: Vec::new(),
            told: Vec::new(),
            made: 0,
            asks: 0,
        }
    }

    fn start(&mut self) -> &mut Run {
        self.state = State::started();
        self.done.clear();
        self.timers.clear();
        self.settle();
        self.ledger(self.delayed);
        self.send(Event::PageListens)
    }

    fn send(&mut self, event: Event) -> &mut Run {
        self.hear(event);
        self.settle();
        self
    }

    fn ledger(&mut self, delayed: bool) -> &mut Run {
        self.delayed = delayed;
        self.send(Event::Ledger { delayed })
    }

    /// So much time goes by.
    fn pass(&mut self, ms: i64) -> &mut Run {
        let end = self.now + ms;
        while let Some(next) = (0..self.timers.len()).filter(|n| self.timers[*n].2 <= end).min_by_key(|n| self.timers[*n].2) {
            let (_, event, due) = self.timers.remove(next);
            self.now = due;
            self.send(event);
        }
        self.now = end;
        self
    }

    fn hear(&mut self, event: Event) {
        self.state = update(&self.state, event).state.unwrap_or_else(|| self.state.clone());
    }

    fn settle(&mut self) {
        for _ in 0..100 {
            let new = |work: Work<Effect, Event>| if let Work::Run(effect) = work { Some(effect).filter(|effect| !self.done.contains(effect)) } else { None };
            let Some(effect) = work(&self.state).into_iter().find_map(new) else { return self.set_timers() };
            self.done.push(effect.clone());
            if let Some(event) = self.carry_out(effect) {
                self.hear(event);
            }
        }
        panic!("it does not come to rest");
    }

    fn set_timers(&mut self) {
        let owed: Vec<(Duration, Event)> = work(&self.state).into_iter().filter_map(|work| if let Work::After(delay, event) = work { Some((delay, event)) } else { None }).collect();
        self.timers.retain(|(delay, event, _)| owed.iter().any(|(owed, of)| owed == delay && of == event));
        for (delay, event) in owed {
            if !self.timers.iter().any(|(set, of, _)| *set == delay && *of == event) {
                self.timers.push((delay, event, self.now + delay.as_millis() as i64));
            }
        }
    }

    fn carry_out(&mut self, effect: Effect) -> Option<Event> {
        Some(match effect {
            Effect::Read { ticket } => Event::Read { ticket, file: self.file.clone() },
            Effect::KeepDamaged { ticket } => Event::DamagedKept { ticket, kept_as: self.keep("unreadable").map(str::to_string) },
            Effect::KeepWayBack { ticket } => Event::WayBackKept { ticket, kept: self.keep("v2").is_some() },
            Effect::Write { ticket, content } => {
                if self.writable {
                    self.file = Read::Held(content);
                }
                Event::Written { ticket, landed: self.writable }
            }
            Effect::ReadClock { look } => Event::Clock { look, at: moment(self.now, &utc()) },
            Effect::Make { ticket, week } => {
                self.made += 1;
                let ledger = Figures { held_back: self.held_back, ..figures(self.rows.clone()) };
                let reply = answer(&ledger, &questions(week), &Overcounted::default(), self.now, &utc()).unwrap();
                if let Some(late) = self.meanwhile.take() {
                    self.rows.push(late);
                    self.delayed = false;
                    self.hear(Event::Ledger { delayed: false });
                }
                Event::Made { ticket, made: self.answers.then(|| made(week, reply).unwrap()) }
            }
            Effect::Ask { attempt, digest } => {
                self.asks += 1;
                match self.page {
                    Page::SaysNothing => return None,
                    Page::Refuses => Event::Answered { attempt, shown: false },
                    Page::Shows => {
                        self.told.push(*digest);
                        Event::Answered { attempt, shown: true }
                    }
                }
            }
        })
    }

    fn keep(&mut self, name: &'static str) -> Option<&'static str> {
        self.keeps.then(|| {
            self.kept.push(name);
            name
        })
    }

    /// The Monday, the cost and the mark of each digest told since this was
    /// last asked.
    fn heard(&mut self) -> Vec<(Day, Option<f64>, bool)> {
        std::mem::take(&mut self.told).into_iter().map(|digest| (digest.week, cost(&digest.totals), digest.incomplete)).collect()
    }
}

fn cost(totals: &Answer) -> Option<f64> {
    if let Found::Totals { sum, .. } = &totals.found { sum.all.cost_usd } else { panic!("{totals:?}") }
}

/// Monday morning, and the week before the last one was told.
fn monday() -> Run {
    Run::at(at(21, 8, 0), Read::Held(filed(7)))
}

#[test]
fn the_last_week_is_told_once_over_a_restart_too() {
    let mut run = monday();
    run.start();
    assert_eq!(run.heard(), [(day(14), Some(3.0), false)]);
    assert_eq!((run.file.clone(), run.kept.clone()), (Read::Held(filed(14)), vec!["v2"]));
    run.pass(5 * DAY_MS).start().pass(HOUR_MS);
    assert_eq!((run.heard(), run.made), (vec![], 1));
}

#[test]
fn it_says_what_the_weekly_tab_says_of_that_week() {
    let mut run = monday();
    run.start();
    let Digest { totals, models, .. } = run.told.remove(0);
    let span = Period::Week { of: Some(Date(day(14))) };
    assert_eq!(totals.question, Question::Totals { span, scope: None, measure: Measure::Spend, compare: true });
    assert!(matches!(totals.found, Found::Totals { comparison: Some(_), .. }), "against the week before");
    let Found::Groups { groups, .. } = models.found else { panic!("no groups") };
    assert!(matches!(&groups[..], [first] if matches!(&first.of, GroupOf::Model { .. }) && first.share == Some(1.0)), "{groups:?}");
}

#[test]
fn usage_without_a_price_is_usage() {
    let mut run = monday();
    run.rows = vec![unpriced(at(16, 10, 0), "s", tokens(5.0, 0.0, 0.0, 0.0))];
    run.start();
    assert_eq!(run.heard(), [(day(14), None, false)]);
}

#[test]
fn the_monday_that_begins_while_the_app_runs_brings_it() {
    let mut run = Run::at(at(20, 22, 30), Read::Held(filed(7)));
    run.start();
    assert_eq!(run.heard(), []);
    run.pass(89 * MINUTE);
    assert_eq!(run.heard(), []);
    run.pass(MINUTE);
    assert_eq!(run.heard(), [(day(14), Some(3.0), false)]);
}

#[test]
fn a_week_without_usage_is_passed_over_and_not_looked_at_again() {
    let mut run = monday();
    run.rows.clear();
    run.start().pass(10 * HOUR_MS);
    assert_eq!((run.heard(), run.made, run.file.clone()), (vec![], 1, Read::Held(filed(14))));
    // Entries set aside may stay so for good.
    let mut run = monday();
    run.rows.clear();
    run.held_back = 3;
    run.start();
    assert_eq!((run.heard(), run.file.clone()), (vec![], Read::Held(filed(14))));
}

#[test]
fn of_the_weeks_missed_only_the_last_is_told_and_a_clock_set_back_tells_nothing() {
    let mut run = Run::at(at(28, 8, 0), Read::Held(filed(7)));
    run.rows.push(used(at(23, 10, 0), 2_000.0));
    run.start();
    assert_eq!(run.heard(), [(day(21), Some(2.0), false)]);
    run.now -= 7 * DAY_MS;
    run.start().pass(2 * HOUR_MS);
    assert_eq!((run.heard(), run.file.clone()), (vec![], Read::Held(filed(21))));
}

// Usage that is late, and entries set aside.

#[test]
fn nothing_is_told_before_the_ledger_is_loaded() {
    let mut run = monday();
    run.settle();
    run.send(Event::PageListens).pass(3 * DAY_MS);
    assert_eq!((run.made, run.heard()), (0, vec![]));
    run.ledger(false);
    assert_eq!(run.heard(), [(day(14), Some(3.0), false)]);
}

#[test]
fn it_waits_for_late_usage_and_has_it() {
    let mut run = monday();
    run.delayed = true;
    run.start().pass(3 * HOUR_MS);
    assert_eq!((run.made, run.heard()), (0, vec![]));
    run.rows.push(used(at(17, 10, 0), 1_000.0));
    run.ledger(false);
    assert_eq!(run.heard(), [(day(14), Some(4.0), false)]);
}

#[test]
fn it_waits_for_a_day_from_monday_however_often_the_app_is_quit() {
    let mut run = Run::at(at(21, 7, 0), Read::Held(filed(7)));
    run.delayed = true;
    for _ in 0..2 {
        run.start().pass(8 * HOUR_MS);
        assert_eq!(run.heard(), []);
    }
    run.start().pass(59 * MINUTE);
    assert_eq!(run.heard(), []);
    run.pass(MINUTE);
    assert_eq!(run.heard(), [(day(14), Some(3.0), true)]);
}

#[test]
fn an_app_started_later_in_the_week_waits_an_hour() {
    let mut run = Run::at(at(24, 15, 20), Read::Held(filed(7)));
    run.delayed = true;
    run.start().pass(59 * MINUTE);
    assert_eq!(run.heard(), []);
    run.pass(MINUTE);
    assert_eq!(run.heard(), [(day(14), Some(3.0), true)]);
}

/// As the time service of a computer does it.
#[test]
fn a_clock_set_back_a_little_does_not_make_the_hour_two() {
    let mut run = Run::at(at(24, 15, 20), Read::Held(filed(7)));
    run.delayed = true;
    run.start().pass(59 * MINUTE);
    run.now -= 1;
    run.timers.iter_mut().for_each(|(_, _, due)| *due -= 1);
    run.pass(MINUTE);
    assert_eq!(run.heard(), []);
    run.pass(1);
    assert_eq!(run.heard(), [(day(14), Some(3.0), true)]);
}

#[test]
fn entries_set_aside_are_not_waited_for_and_are_said_to_be_missing() {
    let mut run = monday();
    run.held_back = 1;
    run.start();
    assert_eq!(run.heard(), [(day(14), Some(3.0), true)]);
}

#[test]
fn a_week_that_shows_no_usage_while_some_is_late_stays_due() {
    let stuck = || {
        let mut run = Run::at(at(22, 9, 0), Read::Held(filed(7)));
        run.rows.clear();
        run.delayed = true;
        run.start().pass(HOUR_MS);
        assert_eq!((run.made, run.heard(), run.file.clone()), (1, vec![], Read::Held(filed(7))));
        run.pass(HOUR_MS - 1);
        assert_eq!(run.made, 1, "not in a loop");
        run
    };
    let late = used(at(16, 10, 0), 3_000.0);
    let mut run = stuck();
    run.rows.push(late.clone());
    run.ledger(false);
    assert_eq!(run.heard(), [(day(14), Some(3.0), false)]);
    // One batch is booked, another stays stuck.
    let mut run = stuck();
    run.rows.push(late.clone());
    run.pass(1);
    assert_eq!(run.heard(), [(day(14), Some(3.0), true)]);
    // The app is started anew in between.
    let mut run = stuck();
    run.rows.push(late);
    run.delayed = false;
    run.start();
    assert_eq!(run.heard(), [(day(14), Some(3.0), false)]);
}

#[test]
fn what_is_booked_while_the_digest_is_made_is_not_missed() {
    let mut run = Run::at(at(22, 9, 0), Read::Held(filed(7)));
    run.rows.clear();
    run.delayed = true;
    run.meanwhile = Some(used(at(16, 10, 0), 3_000.0));
    run.start().pass(HOUR_MS);
    assert_eq!((run.made, run.heard()), (2, vec![(day(14), Some(3.0), false)]));
}

/// The figures were made without it.
#[test]
fn a_digest_begun_while_usage_was_late_says_so() {
    let mut run = Run::at(at(22, 9, 0), Read::Held(filed(7)));
    run.delayed = true;
    run.meanwhile = Some(used(at(17, 10, 0), 1_000.0));
    run.start().pass(HOUR_MS);
    assert_eq!(run.heard(), [(day(14), Some(3.0), true)]);
}

// The page.

#[test]
fn what_was_not_shown_is_made_again_only_when_the_page_listens_anew() {
    let mut run = monday();
    run.page = Page::Refuses;
    run.start();
    for _ in 0..10 {
        run.ledger(true).ledger(false);
    }
    run.pass(5 * HOUR_MS);
    assert_eq!((run.made, run.asks, run.file.clone()), (1, 1, Read::Held(filed(7))));
    run.rows.push(used(at(17, 10, 0), 1_000.0));
    run.page = Page::Shows;
    run.send(Event::PageListens);
    assert_eq!((run.made, run.heard()), (2, vec![(day(14), Some(4.0), false)]));
}

/// It was found without usage first, and refused after.
#[test]
fn a_refused_one_is_not_made_each_hour_though_the_week_had_seemed_empty() {
    let mut run = Run::at(at(22, 9, 0), Read::Held(filed(7)));
    (run.page, run.delayed) = (Page::Refuses, true);
    run.rows.clear();
    run.start().pass(HOUR_MS);
    run.rows.push(used(at(16, 10, 0), 3_000.0));
    run.pass(5 * HOUR_MS);
    assert_eq!((run.made, run.asks), (2, 1));
}

#[test]
fn what_had_no_answer_is_asked_again_with_the_next_look_at_the_clock_and_a_late_yes_ends_it() {
    let mut run = monday();
    run.page = Page::SaysNothing;
    run.start().pass(59 * MINUTE);
    assert_eq!(run.asks, 1);
    run.pass(MINUTE);
    assert_eq!(run.asks, 2);
    run.send(Event::Answered { attempt: 0, shown: true }).pass(5 * HOUR_MS);
    assert_eq!((run.asks, run.file.clone()), (2, Read::Held(filed(14))));
}

#[test]
fn a_yes_of_last_week_says_nothing_of_this_one() {
    let mut run = Run::at(at(27, 23, 30), Read::Held(filed(7)));
    run.page = Page::SaysNothing;
    run.rows.push(used(at(23, 10, 0), 2_000.0));
    run.start().pass(20 * MINUTE);
    run.page = Page::Refuses;
    run.pass(20 * MINUTE).send(Event::Answered { attempt: 0, shown: true });
    assert_eq!((run.asks, run.file.clone()), (2, Read::Held(filed(7))));
    run.page = Page::Shows;
    run.send(Event::PageListens);
    assert_eq!(run.heard(), [(day(21), Some(2.0), false)]);
}

#[test]
fn figures_that_cannot_be_had_are_asked_for_again() {
    let mut run = monday();
    run.answers = false;
    run.start().pass(4 * SECOND);
    assert_eq!((run.made, run.heard()), (1, vec![]));
    run.answers = true;
    run.pass(SECOND);
    assert_eq!((run.made, run.heard()), (2, vec![(day(14), Some(3.0), false)]));
}

// The file.

#[test]
fn a_file_that_cannot_be_read_is_waited_for() {
    let mut run = Run::at(at(21, 8, 0), Read::Refused);
    run.start().pass(MINUTE);
    assert_eq!((run.made, run.state.trouble(), run.file.clone()), (0, Some(Trouble::Unreadable), Read::Refused));
    run.file = Read::Held(filed(14));
    run.pass(MINUTE);
    assert_eq!((run.made, run.state.trouble()), (0, None), "that week was told");
}

#[test]
fn a_missing_file_and_a_damaged_one_tell_the_last_week_and_the_damaged_one_is_kept() {
    for (file, kept) in [(Read::Missing, None), (Read::NotUnderstood, Some("unreadable"))] {
        let mut run = Run::at(at(21, 8, 0), file);
        run.start();
        assert_eq!((run.heard(), run.file.clone()), (vec![(day(14), Some(3.0), false)], Read::Held(filed(14))));
        assert_eq!((run.kept.first().copied(), run.kept.len()), (kept, usize::from(kept.is_some())));
        assert_eq!(run.state.trouble(), kept.map(|kept| Trouble::Damaged { kept_as: kept.into() }));
    }
}

#[test]
fn a_file_is_not_written_over_without_its_copy_and_the_week_is_told_once_all_the_same() {
    for file in [Read::Held(filed(7)), Read::NotUnderstood] {
        let mut run = Run::at(at(21, 8, 0), file.clone());
        run.keeps = false;
        run.start().pass(3 * HOUR_MS);
        assert_eq!((run.heard().len(), run.file.clone(), run.state.trouble()), (1, file, Some(Trouble::NotWritten)));
        run.keeps = true;
        run.pass(MINUTE);
        assert_eq!((run.file.clone(), run.kept.len()), (Read::Held(filed(14)), 1));
    }
}

#[test]
fn a_week_that_could_not_be_written_is_written_later_with_what_a_newer_build_wrote_beside_it() {
    let beside = Map::from_iter([("shown".to_string(), Value::from(7))]);
    let mut run = Run::at(at(21, 8, 0), Read::Held(Filed { beside: beside.clone(), ..filed(7) }));
    run.writable = false;
    run.start();
    assert_eq!(run.state.trouble(), Some(Trouble::NotWritten));
    run.writable = true;
    run.pass(5 * SECOND);
    assert_eq!((run.file.clone(), run.state.trouble(), run.kept.len()), (Read::Held(Filed { beside, ..filed(14) }), None, 1));
}

/// Of 25 October 2026 a clock in Berlin shows an hour twice.
#[test]
fn a_week_is_as_long_as_the_reader_s_calendar_has_it() {
    let berlin = Zone::named("Europe/Berlin").unwrap();
    let sunday = Day::new(2026, 10, 25).unwrap();
    let now = sunday.at(Hands::new(23, 30).unwrap(), &berlin).unwrap();
    let moment = moment(now, &berlin).unwrap();
    assert_eq!(moment.monday, Day::new(2026, 10, 19).unwrap());
    assert_eq!((moment.next_monday - moment.monday_began, moment.next_monday - now), (7 * DAY_MS + HOUR_MS, 30 * MINUTE));
    assert_eq!(moment.again(None), Duration::from_secs(30 * 60));
}
