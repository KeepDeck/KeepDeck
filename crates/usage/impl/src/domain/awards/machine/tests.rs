use super::*;
use keepdeck_fsm::Work;

const DAY: &str = "dayTokens-1000000";
const LATER_DAY: &str = "daySessions-5";
const TOKENS: &str = "tokens-1000000";
const SPEND: &str = "spendUsd-10";
const HOURS: &str = "sessionHours-8";
const SESSIONS: &str = "sessions-1";

fn ids(of: &[&str]) -> BTreeSet<String> {
    of.iter().map(|id| id.to_string()).collect()
}

fn filed(version: u64, notified: &[&str], kept: &[&str]) -> Filed {
    Filed { version, notified: ids(notified), kept: ids(kept), beside: Map::new() }
}

fn earning(earned: &[&str]) -> Earning {
    Earning { earned: ids(earned), ..Earning::default() }
}

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Shows,
    Refuses,
    SaysNothing,
}

/// The machine beside a disk and a page.
struct Run {
    state: State,
    file: Read<Filed>,
    copy: Read<Filed>,
    older: Option<Older>,
    file_is_writable: bool,
    copy_is_writable: bool,
    /// Copies of what is about to be written over can be made.
    keeps: bool,
    kept: Vec<String>,
    page: Page,
    /// Handed over already: the runtime does each once.
    done: Vec<Effect>,
    /// What the user was told, notice by notice.
    told: Vec<String>,
    asks: usize,
}

impl Run {
    fn on(file: Read<Filed>, copy: Read<Filed>) -> Run {
        Run {
            state: State::started(),
            file,
            copy,
            older: Some(Older::default()),
            file_is_writable: true,
            copy_is_writable: true,
            keeps: true,
            kept: Vec::new(),
            page: Page::Shows,
            done: Vec::new(),
            told: Vec::new(),
            asks: 0,
        }
    }

    /// The app is started, and its page is there.
    fn start(&mut self) -> &mut Run {
        self.start_unheard();
        self.send(Event::PageListens)
    }

    fn start_unheard(&mut self) -> &mut Run {
        self.state = State::started();
        self.done.clear();
        self.settle();
        self
    }

    fn send(&mut self, event: Event) -> &mut Run {
        self.hear(event);
        self.settle();
        self
    }

    fn measure(&mut self, earned: &[&str]) -> &mut Run {
        self.send(Event::Measured(earning(earned)))
    }

    fn measure_delayed(&mut self, earned: &[&str]) -> &mut Run {
        self.send(Event::Measured(Earning { delayed: true, ..earning(earned) }))
    }

    /// Every pause and every wait for an answer is over once.
    fn wait(&mut self) -> &mut Run {
        let due: Vec<Event> = work(&self.state).into_iter().filter_map(|work| if let Work::After(_, event) = work { Some(event) } else { None }).collect();
        due.into_iter().for_each(|event| self.hear(event));
        self.settle();
        self
    }

    fn hear(&mut self, event: Event) {
        self.state = update(&self.state, event).state.unwrap_or_else(|| self.state.clone());
    }

    fn settle(&mut self) {
        for _ in 0..100 {
            let new = |work: Work<Effect, Event>| if let Work::Run(effect) = work { Some(effect).filter(|effect| !self.done.contains(effect)) } else { None };
            let Some(effect) = work(&self.state).into_iter().find_map(new) else { return };
            self.done.push(effect.clone());
            if let Some(event) = self.carry_out(effect) {
                self.hear(event);
            }
        }
        panic!("it does not come to rest");
    }

    fn carry_out(&mut self, effect: Effect) -> Option<Event> {
        Some(match effect {
            Effect::Read { ticket } => Event::Read { ticket, file: self.file.clone(), copy: self.copy.clone() },
            Effect::ReadOlder { ticket } => Event::OlderRead { ticket, older: self.older.clone() },
            Effect::KeepDamaged { which, ticket } => {
                let name = format!("{which:?} unreadable {}", self.kept.len());
                Event::DamagedKept { which, ticket, kept_as: self.keep(name) }
            }
            Effect::KeepWayBack { ticket, version } => {
                assert_eq!(self.file, Read::Held(filed_of(&self.file)), "a file that is understood");
                Event::WayBackKept { ticket, kept: self.keep(format!("v{version}")).is_some() }
            }
            Effect::Write { which, ticket, content } => {
                let (lies, landed) = match which {
                    Which::File => (&mut self.file, self.file_is_writable),
                    Which::Copy => (&mut self.copy, self.copy_is_writable),
                };
                if landed {
                    *lies = Read::Held(content);
                }
                Event::Written { which, ticket, landed }
            }
            Effect::Ask { attempt, ids } => {
                self.asks += 1;
                match self.page {
                    Page::SaysNothing => return None,
                    Page::Refuses => Event::Answered { attempt, shown: BTreeSet::new() },
                    Page::Shows => {
                        self.told.extend(ids.iter().cloned());
                        Event::Answered { attempt, shown: ids.into_iter().collect() }
                    }
                }
            }
        })
    }

    fn keep(&mut self, name: String) -> Option<String> {
        self.keeps.then(|| {
            self.kept.push(name.clone());
            name
        })
    }

    /// What the user was told since this was last asked.
    fn heard(&mut self) -> Vec<String> {
        std::mem::take(&mut self.told)
    }

    /// The file, which its copy has to equal.
    fn saved(&self) -> Filed {
        assert_eq!(self.file, self.copy);
        filed_of(&self.file)
    }

    fn won(&self) -> BTreeSet<String> {
        self.state.won().cloned().expect("the file is read")
    }
}

fn filed_of(read: &Read<Filed>) -> Filed {
    if let Read::Held(filed) = read { filed.clone() } else { panic!("{read:?}") }
}

fn held(version: u64, notified: &[&str], kept: &[&str]) -> Read<Filed> {
    Read::Held(filed(version, notified, kept))
}

/// An app of this version that was told of `notified`, and won `kept`.
fn settled(notified: &[&str], kept: &[&str]) -> Run {
    let kept = [notified, kept].concat();
    let mut run = Run::on(held(VERSION, notified, &kept), held(VERSION, notified, &kept));
    run.start();
    run
}

// What was won stays won, and each is told once.

#[test]
fn an_award_is_told_once_over_a_restart_too() {
    let mut run = settled(&[SESSIONS], &[]);
    run.measure(&[SESSIONS, TOKENS]);
    assert_eq!(run.heard(), [TOKENS]);
    assert_eq!(run.saved(), filed(VERSION, &[SESSIONS, TOKENS], &[SESSIONS, TOKENS]));
    run.measure(&[SESSIONS, TOKENS]).start().measure(&[SESSIONS, TOKENS]);
    assert_eq!((run.heard(), run.kept.len()), (vec![], 0));
    assert!(!run.done.iter().any(|effect| matches!(effect, Effect::Write { .. })), "a start with nothing new writes nothing");
}

#[test]
fn what_the_ledger_no_longer_earns_stays_won_and_is_not_told_again() {
    let mut run = settled(&[], &[]);
    run.measure(&[TOKENS]).measure(&[]).measure(&[TOKENS]);
    assert_eq!((run.heard(), run.won()), (vec![TOKENS.to_string()], ids(&[TOKENS])));
}

#[test]
fn awards_won_at_once_are_told_in_the_order_of_the_ladders_and_one_of_a_newer_build_not_at_all() {
    let mut run = settled(&[], &["of-a-newer-build", SPEND, DAY, TOKENS]);
    assert_eq!(run.heard(), [TOKENS, SPEND, DAY]);
    assert!(run.saved().kept.contains("of-a-newer-build"));
    assert!(!run.saved().notified.contains("of-a-newer-build"));
}

#[test]
fn nothing_is_asked_while_nobody_listens_and_all_of_it_is_told_once_somebody_does() {
    let mut run = Run::on(held(VERSION, &[], &[]), held(VERSION, &[], &[]));
    run.start_unheard();
    for _ in 0..10 {
        run.measure(&[TOKENS, SPEND]);
    }
    assert_eq!((run.asks, run.saved().kept), (0, ids(&[TOKENS, SPEND])));
    run.send(Event::PageListens);
    assert_eq!((run.asks, run.heard()), (1, vec![TOKENS.to_string(), SPEND.to_string()]));
}

#[test]
fn what_was_won_while_notices_were_off_is_still_owed_after_a_restart() {
    let mut run = settled(&[], &[]);
    run.page = Page::Refuses;
    run.measure(&[TOKENS]).start().measure(&[TOKENS]);
    run.page = Page::Shows;
    run.send(Event::PageListens);
    assert_eq!(run.heard(), [TOKENS]);
}

#[test]
fn what_was_not_shown_is_asked_again_when_the_page_listens_anew_or_with_the_next_award() {
    let mut run = settled(&[], &[]);
    run.page = Page::Refuses;
    run.measure(&[TOKENS]).measure(&[TOKENS]).wait().measure(&[TOKENS]);
    assert_eq!(run.asks, 1);
    run.send(Event::PageListens);
    assert_eq!(run.asks, 2);
    run.page = Page::Shows;
    run.measure(&[TOKENS]);
    assert_eq!(run.asks, 2);
    run.measure(&[TOKENS, SPEND]);
    assert_eq!((run.asks, run.heard()), (3, vec![TOKENS.to_string(), SPEND.to_string()]));
}

#[test]
fn what_had_no_answer_is_asked_again_at_the_next_measuring_and_not_in_a_loop() {
    let mut run = settled(&[], &[]);
    run.page = Page::SaysNothing;
    run.measure(&[TOKENS]).measure(&[TOKENS]);
    assert_eq!(run.asks, 1, "one ask at a time");
    run.wait().wait();
    assert_eq!(run.asks, 1);
    run.measure(&[TOKENS]);
    assert_eq!(run.asks, 2);
}

#[test]
fn a_late_yes_counts_whichever_ask_it_answers() {
    let mut run = settled(&[], &[]);
    run.page = Page::SaysNothing;
    run.measure(&[TOKENS]).wait().measure(&[TOKENS]);
    assert_eq!(run.asks, 2);
    run.send(Event::Answered { attempt: 0, shown: ids(&[TOKENS]) });
    run.wait().measure(&[TOKENS]).send(Event::PageListens);
    assert_eq!((run.asks, run.saved().notified), (2, ids(&[TOKENS])));
}

#[test]
fn an_award_the_page_was_never_asked_of_does_not_count_as_told() {
    let mut run = settled(&[], &[]);
    run.send(Event::Answered { attempt: 0, shown: ids(&[TOKENS]) }).measure(&[TOKENS]);
    assert_eq!(run.heard(), [TOKENS]);
}

// A file of an older version, and what only our own change wins.

#[test]
fn a_file_of_version_3_becomes_one_of_today_even_if_nothing_is_new() {
    let mut run = Run::on(held(3, &[SESSIONS], &[SESSIONS]), Read::Missing);
    run.start();
    assert_eq!(run.file, held(3, &[SESSIONS], &[SESSIONS]), "not before it is measured");
    run.measure(&[SESSIONS]);
    assert_eq!((run.saved(), run.kept.clone()), (filed(VERSION, &[SESSIONS], &[SESSIONS]), vec!["v3".to_string()]));
    assert_eq!(run.heard(), [""; 0]);
}

#[test]
fn what_the_update_wins_comes_quietly_and_what_is_won_after_it_is_told() {
    let mut run = Run::on(held(3, &[SESSIONS], &[SESSIONS]), Read::Missing);
    run.start().measure(&[SESSIONS, HOURS]);
    assert_eq!((run.heard(), run.won()), (vec![], ids(&[SESSIONS, HOURS])));
    run.measure(&[SESSIONS, HOURS, TOKENS]);
    assert_eq!(run.heard(), [TOKENS]);
    // Once, and not at every start.
    run.start().measure(&[SESSIONS, HOURS, TOKENS, SPEND]);
    assert_eq!(run.heard(), [SPEND]);
}

#[test]
fn what_was_won_before_the_update_and_not_told_is_told() {
    let mut run = Run::on(held(3, &[], &[TOKENS]), Read::Missing);
    run.start();
    assert_eq!(run.heard(), [""; 0], "not before the update is written");
    run.measure(&[TOKENS, HOURS]);
    assert_eq!(run.heard(), [TOKENS]);
}

#[test]
fn a_day_award_of_the_old_calendar_is_won_and_told_and_one_of_the_new_calendar_alone_comes_quietly() {
    let mut run = Run::on(held(2, &[], &[]), Read::Missing);
    let first = Earning { by_utc: ids(&[DAY]), ..earning(&[LATER_DAY, HOURS]) };
    run.start().send(Event::Measured(first.clone()));
    assert_eq!((run.heard(), run.saved()), (vec![DAY.to_string()], filed(VERSION, &[DAY, LATER_DAY, HOURS], &[DAY, LATER_DAY, HOURS])));
    // From version 3 on it was on the reader's days already.
    let mut run = Run::on(held(3, &[], &[]), Read::Missing);
    run.start().send(Event::Measured(first));
    assert_eq!((run.heard(), run.won()), (vec![], ids(&[LATER_DAY, HOURS])));
}

#[test]
fn an_old_id_moves_one_step_and_stays_won_though_the_ledger_does_not_earn_it() {
    let mut run = Run::on(held(1, &["spendUsd-1"], &[]), Read::Missing);
    run.start().measure(&[]);
    assert_eq!((run.won(), run.kept.clone()), (ids(&["spendUsd-10"]), vec!["v1".to_string()]));
    run.start().measure(&[]);
    assert_eq!((run.won(), run.heard()), (ids(&["spendUsd-10"]), vec![]));
}

#[test]
fn each_of_the_two_is_carried_over_by_its_own_version_and_the_higher_one_counts() {
    let mut run = Run::on(held(1, &["spendUsd-1"], &[]), held(VERSION, &["spendUsd-10"], &["spendUsd-10"]));
    run.start();
    assert_eq!((run.saved(), run.kept.clone()), (filed(VERSION, &["spendUsd-10"], &["spendUsd-10"]), vec!["v1".to_string()]));
    run.measure(&["spendUsd-10", HOURS]);
    assert_eq!(run.heard(), [HOURS], "the quiet part ran before");
}

#[test]
fn day_awards_stay_quiet_while_usage_is_late_after_the_move_of_the_days_and_no_others() {
    let mut run = Run::on(held(2, &[], &[]), Read::Missing);
    run.start().measure_delayed(&[SESSIONS]);
    assert_eq!(run.saved().version, VERSION);
    run.measure_delayed(&[SESSIONS, DAY, TOKENS]);
    assert_eq!((run.heard(), run.saved().notified), (vec![TOKENS.to_string()], ids(&[SESSIONS, DAY, TOKENS])));
    let mut run = Run::on(held(3, &[], &[]), Read::Missing);
    run.start().measure_delayed(&[SESSIONS]).measure_delayed(&[SESSIONS, DAY]);
    assert_eq!(run.heard(), [DAY]);
}

#[test]
fn a_late_row_booked_after_a_restart_wins_its_award_and_tells_of_it_at_most_once() {
    let mut run = Run::on(held(2, &[], &[]), Read::Missing);
    run.start().measure_delayed(&[SESSIONS]).start().measure_delayed(&[SESSIONS]).measure(&[SESSIONS, DAY]).start().measure(&[SESSIONS, DAY]);
    assert!(run.won().contains(DAY));
    assert_eq!(run.heard(), [DAY]);
}

/// The state that has the late row has nothing delayed any more.
#[test]
fn the_measuring_that_sees_the_late_row_is_the_last_quiet_one() {
    let mut run = Run::on(held(2, &[], &[]), Read::Missing);
    run.start().measure_delayed(&[SESSIONS]).measure(&[SESSIONS, DAY, TOKENS]);
    assert_eq!((run.heard(), run.won()), (vec![TOKENS.to_string()], ids(&[SESSIONS, DAY, TOKENS])));
    run.measure_delayed(&[SESSIONS, DAY, TOKENS, LATER_DAY]);
    assert_eq!(run.heard(), [LATER_DAY], "over for good");
}

#[test]
fn with_nothing_late_at_the_update_the_next_day_award_is_told() {
    let mut run = Run::on(held(2, &[], &[]), Read::Missing);
    run.start().measure(&[SESSIONS]).measure(&[SESSIONS, DAY]);
    assert_eq!(run.heard(), [DAY]);
}

// No file, a lost one, a damaged one.

#[test]
fn a_new_user_is_told_all_but_what_only_the_new_calendar_earns_and_gets_a_file() {
    let mut run = Run::on(Read::Missing, Read::Missing);
    run.start();
    assert_eq!((run.asks, run.file.clone()), (0, Read::Missing));
    run.send(Event::Measured(Earning { by_utc: ids(&[DAY]), ..earning(&[DAY, LATER_DAY, TOKENS]) }));
    assert_eq!(run.heard(), [TOKENS, DAY]);
    assert_eq!(run.saved().notified, ids(&[DAY, LATER_DAY, TOKENS]));
    let mut run = Run::on(Read::Missing, Read::Missing);
    run.start().measure(&[]);
    assert_eq!((run.saved(), run.kept.len()), (filed(VERSION, &[], &[]), 0));
}

#[test]
fn a_file_that_is_gone_is_taken_up_from_its_copy_without_a_notice() {
    let mut run = Run::on(Read::Missing, held(VERSION, &[SESSIONS], &[SESSIONS, SPEND]));
    run.start().measure(&[SESSIONS, TOKENS]);
    assert_eq!((run.heard(), run.saved()), (vec![SPEND.to_string()], filed(VERSION, &[SESSIONS, SPEND, TOKENS], &[SESSIONS, SPEND, TOKENS])));
    // A copy that says nothing still says that this is no new user.
    let mut run = Run::on(Read::Missing, Read::Missing);
    run.older = Some(Older { any: true, understood: Vec::new() });
    run.start().measure(&[TOKENS]);
    assert_eq!((run.heard(), run.won()), (vec![], ids(&[TOKENS])));
}

#[test]
fn a_damaged_file_costs_no_award_and_brings_no_notice() {
    let mut run = Run::on(Read::NotUnderstood, held(VERSION, &[SESSIONS, "models-3"], &[SESSIONS, "models-3"]));
    run.start().measure(&[SESSIONS, TOKENS]);
    assert_eq!((run.heard(), run.saved().kept), (vec![], ids(&[SESSIONS, TOKENS, "models-3"])));
    assert_eq!(run.state.trouble(), Some(Trouble::Damaged { kept_as: "File unreadable 0".into() }));
    // Again, with a start in between that had nothing to say.
    run.start();
    assert_eq!(run.state.trouble(), None);
    run.file = Read::NotUnderstood;
    run.start().measure(&[]);
    assert_eq!((run.won(), run.heard()), (ids(&[SESSIONS, TOKENS, "models-3"]), vec![]));
    assert_eq!(run.kept, ["File unreadable 0", "File unreadable 1"]);
}

#[test]
fn a_damaged_file_without_any_copy_is_no_reason_for_a_flood_of_notices() {
    let mut run = Run::on(Read::NotUnderstood, Read::Missing);
    run.start().measure(&[SESSIONS, TOKENS, DAY]);
    assert_eq!((run.heard(), run.saved().notified), (vec![], ids(&[SESSIONS, TOKENS, DAY])));
}

/// Builds before the days moved counted so, and the file may be of one.
#[test]
fn without_a_file_what_only_days_of_utc_earn_is_won_without_a_notice() {
    let first = Earning { by_utc: ids(&[DAY, LATER_DAY]), ..earning(&[DAY]) };
    for (file, told) in [(Read::NotUnderstood, vec![]), (Read::Missing, vec![DAY.to_string()])] {
        let mut run = Run::on(file, Read::Missing);
        run.start().send(Event::Measured(first.clone()));
        assert_eq!((run.heard(), run.saved()), (told, filed(VERSION, &[DAY, LATER_DAY], &[DAY, LATER_DAY])));
    }
}

#[test]
fn a_damaged_file_that_cannot_be_kept_stays_and_holds_up_no_notice() {
    let mut run = Run::on(Read::NotUnderstood, held(VERSION, &[SESSIONS], &[SESSIONS, TOKENS]));
    run.keeps = false;
    run.start().measure(&[SESSIONS]).wait();
    assert_eq!((run.heard(), run.asks), (vec![TOKENS.to_string()], 1), "the copy says all of it");
    assert_eq!((run.file.clone(), run.state.trouble()), (Read::NotUnderstood, Some(Trouble::NotWritten)));
}

#[test]
fn older_copies_bring_back_what_only_they_hold_and_silence_nothing_that_is_owed() {
    let mut run = Run::on(Read::NotUnderstood, held(VERSION, &[SESSIONS], &[SESSIONS, TOKENS]));
    run.older = Some(Older { any: true, understood: vec![filed(1, &["spendUsd-1"], &[]), filed(2, &["models-3"], &[]), filed(3, &[], &[TOKENS, "models-10"])] });
    run.start().measure(&[]);
    assert_eq!(run.won(), ids(&[SESSIONS, TOKENS, "spendUsd-10", "models-3", "models-10"]));
    assert_eq!(run.heard(), [TOKENS], "won and not told, by the newest copy");
}

#[test]
fn a_good_file_asks_no_older_copy() {
    let mut run = Run::on(held(VERSION, &[], &[]), Read::NotUnderstood);
    run.older = None;
    run.start().measure(&[TOKENS]);
    assert_eq!((run.heard(), run.state.trouble()), (vec![TOKENS.to_string()], None));
}

#[test]
fn a_damaged_copy_beside_a_good_file_is_kept_and_written_anew_and_nobody_has_to_know() {
    let mut run = Run::on(held(VERSION, &[SESSIONS], &[SESSIONS]), Read::NotUnderstood);
    run.start();
    assert_eq!((run.saved(), run.kept.clone(), run.state.trouble()), (filed(VERSION, &[SESSIONS], &[SESSIONS]), vec!["Copy unreadable 0".to_string()], None));
    // One that cannot be kept is not written over; the file is written.
    let mut run = Run::on(held(VERSION, &[], &[]), Read::NotUnderstood);
    run.keeps = false;
    run.start().measure(&[TOKENS]);
    assert_eq!((run.file.clone(), run.copy.clone()), (held(VERSION, &[TOKENS], &[TOKENS]), Read::NotUnderstood));
    assert_eq!(run.state.trouble(), Some(Trouble::NoCopy));
    // It is named where it was all there was.
    let mut run = Run::on(Read::Missing, Read::NotUnderstood);
    run.start().measure(&[TOKENS]);
    assert_eq!((run.heard(), run.state.trouble()), (vec![], Some(Trouble::Damaged { kept_as: "Copy unreadable 0".into() })));
}

#[test]
fn what_one_of_the_two_lacks_the_other_brings_and_both_have_it_then() {
    let mut run = Run::on(held(3, &[SESSIONS], &[SESSIONS]), held(VERSION, &[SESSIONS, "models-3"], &[SESSIONS, "models-3", TOKENS]));
    run.start();
    assert_eq!(run.heard(), [TOKENS]);
    assert_eq!(run.saved().kept, ids(&[SESSIONS, "models-3", TOKENS]));
    // An older build added one to the file alone.
    run.file = held(VERSION, &[SESSIONS, "models-3", TOKENS, SPEND], &[SESSIONS, "models-3", TOKENS, SPEND]);
    run.start();
    assert_eq!((run.saved().notified.contains(SPEND), run.heard()), (true, vec![]));
}

// Files that cannot be read or written.

#[test]
fn a_file_that_cannot_be_read_is_waited_for_and_what_was_won_meanwhile_joins() {
    for unreadable in ["the file", "its copy"] {
        let (file, copy) = (held(VERSION, &[SESSIONS], &[SESSIONS]), held(VERSION, &[SESSIONS], &[SESSIONS]));
        let mut run = match unreadable {
            "the file" => Run::on(Read::Refused, copy.clone()),
            _ => Run::on(file.clone(), Read::Refused),
        };
        run.start().measure(&[SESSIONS, TOKENS]).wait().measure(&[SESSIONS]);
        assert_eq!((run.asks, run.state.won(), run.state.trouble()), (0, None, Some(Trouble::Unreadable)), "{unreadable}");
        assert!(run.file == Read::Refused || run.copy == Read::Refused, "nothing is written");
        (run.file, run.copy) = (file, copy);
        run.wait();
        assert_eq!((run.heard(), run.saved().kept, run.state.trouble()), (vec![TOKENS.to_string()], ids(&[SESSIONS, TOKENS]), None));
    }
}

#[test]
fn beside_a_damaged_file_a_copy_that_cannot_be_read_is_waited_for() {
    let mut run = Run::on(Read::NotUnderstood, Read::Refused);
    run.start().measure(&[SESSIONS]).wait();
    assert_eq!((run.state.trouble(), run.file.clone(), run.kept.len()), (Some(Trouble::Unreadable), Read::NotUnderstood, 0));
    run.copy = held(VERSION, &["models-3"], &["models-3"]);
    run.wait();
    assert_eq!((run.saved().kept, run.heard()), (ids(&[SESSIONS, "models-3"]), vec![]));
}

/// From before 0.32.0: what the user was told of was won.
#[test]
fn a_file_that_only_says_what_was_told_costs_no_award() {
    let mut run = Run::on(held(2, &["models-3"], &[]), Read::Missing);
    run.start().measure(&[]);
    assert_eq!((run.saved(), run.heard()), (filed(VERSION, &["models-3"], &["models-3"]), vec![]));
}

#[test]
fn an_older_copy_that_is_needed_and_cannot_be_read_is_waited_for_too() {
    let mut run = Run::on(Read::NotUnderstood, Read::Missing);
    run.older = None;
    run.start().measure(&[SESSIONS]).wait();
    assert_eq!((run.state.trouble(), run.file.clone(), run.kept.len()), (Some(Trouble::Unreadable), Read::NotUnderstood, 0));
    run.older = Some(Older { any: true, understood: vec![filed(3, &["models-3"], &["models-3"])] });
    run.wait();
    assert_eq!((run.won(), run.heard()), (ids(&[SESSIONS, "models-3"]), vec![]));
}

#[test]
fn the_quiet_part_takes_the_first_measuring_though_the_file_was_read_later() {
    let mut run = Run::on(Read::Refused, Read::Missing);
    run.start().measure(&[HOURS]).wait().measure(&[HOURS, TOKENS]);
    run.file = held(3, &[], &[]);
    run.wait();
    assert_eq!((run.heard(), run.won()), (vec![TOKENS.to_string()], ids(&[HOURS, TOKENS])));
    // And it waits for no booking.
    let mut run = Run::on(Read::Refused, Read::Missing);
    run.start().measure(&[HOURS]);
    run.file = held(3, &[], &[]);
    run.wait();
    assert_eq!((run.saved().version, run.heard()), (VERSION, vec![]));
}

#[test]
fn without_a_way_back_the_file_stays_as_it_was_and_the_copy_holds_what_is_new() {
    let mut run = Run::on(held(3, &[SESSIONS], &[SESSIONS]), Read::Missing);
    run.keeps = false;
    run.start().measure(&[SESSIONS, HOURS]);
    assert_eq!((run.file.clone(), run.copy.clone()), (held(3, &[SESSIONS], &[SESSIONS]), held(VERSION, &[SESSIONS, HOURS], &[SESSIONS, HOURS])));
    assert_eq!(run.state.trouble(), Some(Trouble::NotWritten));
    run.measure(&[SESSIONS, HOURS, TOKENS]);
    assert_eq!(run.heard(), [TOKENS], "the copy is enough to tell of it");
    // Notices off, the app is quit, and the ledger loses it.
    run.page = Page::Refuses;
    run.measure(&[SESSIONS, HOURS, TOKENS, SPEND]).start().measure(&[SESSIONS]);
    assert!(run.won().contains(SPEND));
    run.page = Page::Shows;
    run.send(Event::PageListens);
    assert_eq!(run.heard(), [SPEND]);
    // The version of the copy is not taken for that of the file.
    run.keeps = true;
    run.wait();
    assert_eq!((run.kept.clone(), run.saved().version, run.state.trouble()), (vec!["v3".to_string()], VERSION, None));
}

#[test]
fn while_nothing_can_be_written_nothing_is_told_and_the_quiet_part_runs_once() {
    let mut run = Run::on(held(3, &[SESSIONS], &[SESSIONS]), Read::Missing);
    (run.file_is_writable, run.copy_is_writable) = (false, false);
    run.start().measure(&[SESSIONS, HOURS]).wait().measure(&[SESSIONS, HOURS, TOKENS]).wait();
    assert_eq!((run.asks, run.state.trouble()), (0, Some(Trouble::NotWritten)));
    assert_eq!(run.won(), ids(&[SESSIONS, HOURS, TOKENS]), "shown among the awards all the same");
    (run.file_is_writable, run.copy_is_writable) = (true, true);
    run.wait();
    assert_eq!((run.heard(), run.state.trouble()), (vec![TOKENS.to_string()], None));
    assert_eq!(run.saved().notified, ids(&[SESSIONS, HOURS, TOKENS]));
}

#[test]
fn once_something_was_written_no_notice_waits_for_a_later_save() {
    let mut run = Run::on(held(3, &[], &[]), Read::Missing);
    run.start().measure(&[SESSIONS]);
    (run.file_is_writable, run.copy_is_writable) = (false, false);
    run.measure(&[SESSIONS, TOKENS]);
    assert_eq!((run.heard(), run.state.trouble()), (vec![TOKENS.to_string()], Some(Trouble::NotWritten)));
}

#[test]
fn a_copy_that_cannot_be_written_does_not_hold_up_the_file() {
    let mut run = settled(&[], &[]);
    run.copy_is_writable = false;
    run.measure(&[TOKENS]);
    assert_eq!((run.file.clone(), run.state.trouble()), (held(VERSION, &[TOKENS], &[TOKENS]), Some(Trouble::NoCopy)));
    // Not even while the pause before the next try is on.
    run.measure(&[TOKENS, SPEND]);
    assert_eq!(run.file, held(VERSION, &[TOKENS, SPEND], &[TOKENS, SPEND]));
    run.copy_is_writable = true;
    run.wait();
    assert_eq!((run.saved().kept, run.state.trouble()), (ids(&[TOKENS, SPEND]), None));
}

#[test]
fn a_newer_build_keeps_its_version_and_what_it_wrote_beside_the_ids() {
    let beside = Map::from_iter([("colours".to_string(), Value::from(7))]);
    let newer = Filed { beside: beside.clone(), ..filed(VERSION + 1, &[], &[]) };
    for (file, copy) in [(newer.clone(), newer.clone()), (filed(VERSION, &[], &[]), newer.clone()), (newer.clone(), filed(VERSION, &[], &[]))] {
        let mut run = Run::on(Read::Held(file), Read::Held(copy));
        run.start().measure(&[TOKENS]);
        assert_eq!(run.saved(), Filed { beside: beside.clone(), ..filed(VERSION + 1, &[TOKENS], &[TOKENS]) });
    }
}
