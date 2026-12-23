//! What the machine decides across its parts, on plain `update` and `work`.
//! Each part's own rules have their tests beside it.

use keepdeck_fsm::Work;

use super::super::account::AccountWindow;
use super::super::reading::Filed;
use super::super::window::Period;
use super::kept::Save;
use super::*;

const MINUTE: i64 = 60_000;
const NOW: i64 = 1_797_940_800_000;
const CODEX: &str = "codex";

fn ago(minutes: i64) -> i64 {
    NOW - minutes * MINUTE
}

/// A five-hour window that resets in an hour.
fn window(meter: Option<&str>, used_pct: f64, read_at: i64) -> AccountWindow {
    AccountWindow {
        meter: meter.map(String::from),
        scope: None,
        period: Period { length_ms: Some(300 * MINUTE), starts_at: None, resets_at: Some(NOW + 60 * MINUTE) },
        used_pct,
        parts: vec![],
        read_at,
        read_by: None,
    }
}

/// An account stated whole, read as it was reported.
fn account(at: i64, windows: &[(Option<&str>, f64)]) -> Known {
    let windows = windows.iter().map(|(meter, used_pct)| window(*meter, *used_pct, at)).collect();
    Known { account: Account::Reported { windows, extra: None, at, pane: None }, stated_at: Some(at) }
}

fn claim(at: i64, used_pct: f64) -> Claim {
    Claim {
        agent: CODEX.into(),
        pane: Some("pane-1".into()),
        known: Some(account(at, &[(None, used_pct)])),
        witness: Witness::NotNeeded,
        replay: false,
        taken_at: None,
    }
}

/// A claim that must be proven, with the time its agent's API took so far.
fn proven(at: i64, used_pct: f64, api_ms: f64) -> Claim {
    let counters = Counters { session: "s".into(), cost_usd: 1.0, api_ms };
    Claim { witness: Witness::Seen(counters), ..claim(at, used_pct) }
}

fn limit(meter: Option<&str>) -> LimitWindow {
    let filed = meter.map_or(Filed::Position(0), |meter| Filed::Meter(meter.into()));
    LimitWindow { agent: CODEX.into(), length_ms: Some(300 * MINUTE), scope: None, filed }
}

fn line(meter: Option<&str>, at: i64, used_pct: f64) -> Line {
    let read = Read { used_pct, at, flight_ms: Some(0), resets_at: Some(NOW + 60 * MINUTE) };
    Line { window: limit(meter), read, pane: Some("pane-1".into()) }
}

#[derive(Default)]
struct Run {
    state: State,
}

impl Run {
    /// With both files read: the journal with these lines, and no accounts.
    fn begun(lines: Vec<Line>) -> Run {
        let mut run = Run::default();
        run.last(Some(Accounts::new()));
        run.journal(Some(Journal { lines, torn: false }));
        run
    }

    fn send(&mut self, event: Event) -> Vec<Effect> {
        let next = update(&self.state, event);
        self.state = next.state.unwrap_or_else(|| self.state.clone());
        next.effects
    }

    fn claimed(&mut self, claim: Claim) -> Vec<Effect> {
        self.send(Event::Claimed { claim, now: NOW })
    }

    fn owed(&self) -> Vec<Effect> {
        let run = |work| match work {
            Work::Run(effect) => Some(effect),
            Work::After(..) => None,
        };
        work(&self.state).into_iter().filter_map(run).collect()
    }

    fn journal(&mut self, journal: Option<Journal>) -> Vec<Effect> {
        let attempt = self.owed().into_iter().find_map(|effect| match effect {
            Effect::Journal { attempt, ask: Ask::Load } => Some(attempt),
            _ => None,
        });
        self.send(Event::JournalLoaded { attempt: attempt.expect("the journal is being read"), journal, now: NOW })
    }

    fn last(&mut self, accounts: Option<Accounts>) -> Vec<Effect> {
        let attempt = self.owed().into_iter().find_map(|effect| match effect {
            Effect::Last { attempt, ask: LastAsk::Load } => Some(attempt),
            _ => None,
        });
        self.send(Event::LastLoaded { attempt: attempt.expect("the accounts are being read"), accounts, now: NOW })
    }

    /// The read of the limits that is out.
    fn reading(&self) -> Option<u64> {
        self.owed().into_iter().find_map(|effect| match effect {
            Effect::Read { attempt, .. } => Some(attempt),
            _ => None,
        })
    }

    /// The uses of the windows the account holds.
    fn uses(&self) -> Vec<f64> {
        let Some(Known { account: Account::Reported { windows, .. }, .. }) = self.state.accounts.get(CODEX) else {
            return vec![];
        };
        windows.iter().map(|window| window.used_pct).collect()
    }
}

/// Each portion for the peaks, by its number.
type Handed = Vec<(u64, Vec<Line>)>;
/// Each limit's use.
type Said = Vec<(LimitWindow, f64)>;

/// The lines handed to the peaks, and the limits said.
fn told(effects: &[Effect]) -> (Handed, Option<Said>) {
    let mut handed = Vec::new();
    let mut said = None;
    for effect in effects {
        match effect {
            Effect::Hand { portion, .. } => handed.push((portion.number, portion.lines.clone())),
            Effect::Say(Judgement { limits, .. }) => {
                assert_eq!(said, None, "said once");
                said = Some(limits.iter().map(|judged| (judged.limit.clone(), judged.read.used_pct)).collect());
            }
            other => panic!("asked for by an event: {other:?}"),
        }
    }
    (handed, said)
}

#[test]
fn nothing_is_said_before_both_files_were_looked_for() {
    let said = Some(vec![(limit(None), 40.0)]);
    let journal = || Some(Journal { lines: vec![line(None, ago(20), 30.0)], torn: false });
    let both = || (1, vec![line(None, ago(20), 30.0), line(None, ago(5), 40.0)]);
    let mut run = Run::default();
    assert_eq!(run.claimed(claim(ago(5), 40.0)), []);
    assert_eq!(told(&run.journal(journal())), (vec![both()], None), "the accounts are still to come");
    assert_eq!(told(&run.last(None)), (vec![], said.clone()));
    let mut run = Run::default();
    run.claimed(claim(ago(5), 40.0));
    assert_eq!(run.last(Some(Accounts::new())), []);
    assert_eq!(run.send(Event::Looked { now: NOW }), []);
    assert_eq!(told(&run.journal(journal())), (vec![both()], said));
}

#[test]
fn a_claim_is_kept_handed_on_and_said_and_an_echo_is_not() {
    let mut run = Run::begun(vec![]);
    let new = (vec![(2, vec![line(None, ago(5), 40.0)])], Some(vec![(limit(None), 40.0)]));
    assert_eq!(told(&run.claimed(claim(ago(5), 40.0))), new);
    assert_eq!(run.claimed(claim(ago(5), 40.0)), []);
    assert_eq!(run.claimed(claim(ago(9), 10.0)), [], "older than what is known");
}

#[test]
fn the_last_accounts_never_take_the_place_of_newer_ones_nor_are_kept_twice() {
    let last = |at, used_pct| Some(Accounts::from([(CODEX.to_string(), account(at, &[(None, used_pct)]))]));
    let mut run = Run::default();
    run.claimed(claim(ago(5), 40.0));
    run.last(last(ago(30), 10.0));
    assert_eq!(run.uses(), [40.0]);
    let mut run = Run::default();
    assert_eq!(run.last(last(ago(20), 30.0)), []);
    let effects = run.journal(Some(Journal { lines: vec![line(None, ago(20), 30.0)], torn: false }));
    let once = (vec![(1, vec![line(None, ago(20), 30.0)])], Some(vec![(limit(None), 30.0)]));
    assert_eq!(told(&effects), once);
}

#[test]
fn a_claim_that_must_be_proven_counts_behind_an_answer_and_from_its_start() {
    let mut run = Run::begun(vec![]);
    assert_eq!(run.claimed(proven(ago(90), 40.0, 100.0)), [], "first seen");
    assert_eq!(run.claimed(proven(ago(90), 40.0, 100.0)), [], "an echo");
    assert_eq!(run.claimed(Claim { witness: Witness::Missing, ..claim(ago(90), 40.0) }), []);
    let read = Read { flight_ms: Some(MINUTE), ..line(None, ago(1), 40.0).read };
    let (handed, _) = told(&run.claimed(proven(ago(90), 40.0, 100.0 + MINUTE as f64)));
    assert_eq!(handed, [(2, vec![Line { read, ..line(None, ago(1), 40.0) }])]);
    run.send(Event::Anew { pane: "pane-1".into() });
    assert_eq!(run.claimed(proven(NOW + 1, 50.0, 200.0)), [], "its counters begin anew");
}

#[test]
fn a_proven_claim_was_read_no_later_than_it_was_made() {
    let mut run = Run::begun(vec![]);
    run.claimed(proven(ago(5), 40.0, 100.0));
    let made = Claim { taken_at: Some(ago(3)), ..proven(ago(5), 40.0, 100.0 + MINUTE as f64) };
    let (handed, _) = told(&run.claimed(made));
    let read = Read { flight_ms: Some(MINUTE), ..line(None, ago(4), 40.0).read };
    assert_eq!(handed, [(2, vec![Line { read, ..line(None, ago(4), 40.0) }])]);
}

/// Seen on 23 Dec 2026: a week given back at 99% was told of as 0 and as 99
/// in turn, as answers begun before it ended one after another.
#[test]
fn an_answer_begun_before_a_refill_says_nothing_against_one_begun_after() {
    let mut run = Run::begun(vec![]);
    let mut say = |pane: &str, seconds: i64, used_pct: f64, api_ms: f64| {
        let claim = Claim { pane: Some(pane.into()), ..proven(NOW, used_pct, api_ms) };
        run.send(Event::Claimed { claim, now: NOW + seconds * 1_000 });
        run.uses()
    };
    say("long", 0, 99.0, 0.0);
    say("short", 0, 99.0, 0.0);
    assert_eq!(say("short", 1, 99.0, 1_000.0), [99.0]);
    // Refilled in the fifth second.
    assert_eq!(say("short", 9, 0.0, 4_000.0), [0.0]);
    assert_eq!(say("long", 50, 99.0, 48_000.0), [0.0], "begun in the second");
    assert_eq!(say("long", 60, 1.0, 57_000.0), [1.0], "begun in the fifty-first");
}

#[test]
fn a_replay_counts_only_until_a_session_speaks() {
    let replay = |claim| Claim { replay: true, ..claim };
    let mut run = Run::begun(vec![]);
    assert!(!run.claimed(replay(claim(ago(50), 10.0))).is_empty());
    run.claimed(claim(ago(20), 20.0));
    assert_eq!(run.claimed(replay(claim(ago(5), 90.0))), [], "though stamped later");
    assert_eq!(run.uses(), [20.0]);
}

#[test]
fn a_replay_proves_nothing_and_leaves_the_counters() {
    let mut run = Run::begun(vec![]);
    run.claimed(proven(ago(5), 40.0, 100.0));
    assert_eq!(run.claimed(Claim { replay: true, ..proven(ago(5), 40.0, 101.0) }), []);
    assert!(!run.claimed(proven(ago(5), 40.0, 101.0)).is_empty(), "compared with the last live one");
}

#[test]
fn an_answer_was_read_between_the_question_and_its_arrival() {
    let mut run = Run::begun(vec![]);
    run.send(Event::Declared { agent: CODEX.into() });
    let attempt = run.reading().expect("a declared source is read");
    let answer = Some(account(ago(1), &[(None, 40.0)]));
    let (handed, _) = told(&run.send(Event::Read { attempt, answer, now: NOW }));
    let read = Read { flight_ms: Some(MINUTE), ..line(None, ago(1), 40.0).read };
    assert_eq!(handed, [(2, vec![Line { read, pane: None, ..line(None, ago(1), 40.0) }])]);
}

#[test]
fn a_limit_filed_under_another_meter_goes_on_as_one() {
    let (old, new) = (Some("secondary"), Some("primary"));
    let sent = |at, windows: &[(Option<&str>, f64)]| Claim { known: Some(account(at, windows)), ..claim(at, 0.0) };
    let mut live = Run::begun(vec![]);
    live.claimed(sent(ago(20), &[(old, 40.0)]));
    let effects = live.claimed(sent(ago(10), &[(new, 41.0)]));
    let Some(Effect::Hand { portion, .. }) = effects.first() else { panic!("handed on") };
    assert_eq!(portion.moves, [Move { from: limit(old), to: limit(new), at: ago(10) }], "the peaks hear of it");
    let (handed, said) = told(&effects);
    assert_eq!(handed, [(3, vec![line(new, ago(10), 41.0)])], "kept as it was reported");
    assert_eq!(said, Some(vec![(limit(old), 41.0)]), "and said by its first name");
    let mut loaded = Run::begun(vec![line(old, ago(20), 40.0), line(new, ago(10), 41.0)]);
    for run in [&mut live, &mut loaded] {
        let uses: Vec<f64> = run.state.series(&limit(new)).iter().map(|read| read.used_pct).collect();
        assert_eq!(uses, [40.0, 41.0], "one series");
        run.claimed(sent(ago(5), &[(old, 41.0), (new, 42.0)]));
        assert_eq!(run.state.series(&limit(new)).len(), 2, "two in one report are two limits");
    }
}

#[test]
fn how_all_stands_is_said_again_at_every_beat() {
    let mut run = Run::begun(vec![]);
    run.claimed(claim(ago(5), 40.0));
    let beat = work(&run.state).into_iter().find_map(|work| match work {
        Work::After(lasts, event @ Event::TimeOver(Timer::Beat(_))) => Some((lasts, event)),
        _ => None,
    });
    let (lasts, event) = beat.expect("it beats");
    assert_eq!(lasts.as_secs(), 30);
    assert_eq!(run.send(event.clone()), [Effect::Look]);
    assert_eq!(run.send(event), [], "that beat is over");
    assert_eq!(told(&run.send(Event::Looked { now: NOW })), (vec![], Some(vec![(limit(None), 40.0)])));
}

#[test]
fn only_a_change_of_the_accounts_is_saved() {
    let settles = |run: &Run| run.state.last.times().first().map(|(_, lasts)| lasts.as_secs());
    let mut run = Run::default();
    run.journal(Some(Journal::default()));
    run.last(Some(Accounts::from([(CODEX.to_string(), account(ago(30), &[(None, 10.0)]))])));
    assert_eq!(settles(&run), None, "the file has them");
    run.claimed(claim(ago(5), 40.0));
    assert_eq!(settles(&run), Some(2));
    let (attempt, _) = run.state.last.times()[0];
    run.send(Event::TimeOver(Timer::Last(attempt)));
    let saves = |effect: &Effect| matches!(effect, Effect::Last { ask: LastAsk::Save(saved), .. } if *saved == run.state.accounts);
    assert!(run.owed().iter().any(saves));
}

#[test]
fn a_journal_that_cannot_be_read_does_not_keep_the_limits_unsaid() {
    let mut run = Run::default();
    run.last(None);
    run.claimed(claim(ago(5), 40.0));
    assert_eq!(told(&run.journal(None)), (vec![], Some(vec![(limit(None), 40.0)])));
    let appends = |effect: &Effect| matches!(effect, Effect::Journal { ask: Ask::Save(Save::Append(_)), .. });
    assert!(run.owed().iter().any(appends));
}

#[test]
fn whoever_shows_the_limits_is_told_the_same_as_the_alarms() {
    let mut run = Run::default();
    run.last(None);
    assert_eq!(run.state.standing(), None, "not known yet, which is not the same as none");
    run.journal(Some(Journal { lines: vec![line(None, ago(20), 30.0), line(None, ago(10), 40.0)], torn: false }));
    let first = run.state.standing().expect("looked for").clone();
    assert_eq!((first.number, first.at, first.agents), (1, NOW, vec![]));
    let effects = run.claimed(claim(ago(5), 45.0));
    let Some(Effect::Say(Judgement { limits, .. })) = effects.last() else { panic!("said") };
    let standing = run.state.standing().unwrap();
    let [agent] = &standing.agents[..] else { panic!("one agent") };
    let AccountStanding::Reported { windows, .. } = &agent.account else { panic!("reported") };
    assert_eq!((standing.number, agent.reported_at, agent.old), (2, ago(5), false));
    assert_eq!((&windows[0].limit, windows[0].forecast), (&limits[0].limit, limits[0].forecast));
    let used: Vec<f64> = windows[0].burn.observed.iter().map(|point| point.used_pct).collect();
    assert_eq!((used, windows[0].over), (vec![30.0, 40.0, 45.0], false));
}

#[test]
fn a_report_grows_old_and_a_reset_passes_without_any_reading() {
    let mut run = Run::begun(vec![]);
    run.claimed(claim(ago(0), 45.0));
    let mut at = |minutes: i64| {
        run.send(Event::Looked { now: NOW + minutes * MINUTE });
        let agent = run.state.standing().unwrap().agents[0].clone();
        let AccountStanding::Reported { windows, .. } = agent.account else { panic!("reported") };
        (agent.old, windows[0].over)
    };
    assert_eq!(at(30), (false, false));
    assert_eq!(at(31), (true, false));
    assert_eq!(at(60), (true, true));
}

#[test]
fn an_account_without_windows_is_told_of_as_one() {
    let mut run = Run::begun(vec![]);
    let billed = Known { account: Account::Unavailable { at: ago(5) }, stated_at: Some(ago(5)) };
    run.claimed(Claim { known: Some(billed), ..claim(ago(5), 0.0) });
    assert_eq!(run.state.standing().unwrap().agents[0].account, AccountStanding::Unavailable);
}

#[test]
fn a_page_that_began_anew_is_asked_for_a_read_of_its_own() {
    let mut run = Run::begun(vec![]);
    run.send(Event::Hidden(true));
    run.send(Event::Hidden(false));
    run.send(Event::Declared { agent: CODEX.into() });
    let old = run.reading().unwrap();
    run.send(Event::PageAnew);
    assert_eq!(run.reading(), None, "nobody has said what sources there are");
    run.send(Event::Declared { agent: CODEX.into() });
    assert!(run.reading().is_some_and(|new| new != old));
    let answer = Some(account(ago(1), &[(None, 40.0)]));
    assert_eq!(run.send(Event::Read { attempt: old, answer, now: NOW }), []);
}

#[test]
fn a_limit_that_moved_while_the_app_was_down_is_one_whatever_is_read_first() {
    let (old, new) = (Some("secondary"), Some("primary"));
    let journal = |run: &mut Run| {
        run.journal(Some(Journal { lines: vec![line(old, ago(20), 40.0)], torn: false }));
    };
    let last = |run: &mut Run| {
        run.last(Some(Accounts::from([(CODEX.to_string(), account(ago(20), &[(old, 40.0)]))])));
    };
    let none = |run: &mut Run| {
        run.last(None);
    };
    let claim = |run: &mut Run| {
        run.claimed(Claim { known: Some(account(ago(10), &[(new, 41.0)])), ..claim(ago(10), 0.0) });
    };
    type Step<'a> = &'a dyn Fn(&mut Run);
    let orders: [[Step; 3]; 8] = [
        [&journal, &last, &claim],
        [&journal, &claim, &last],
        [&last, &journal, &claim],
        [&last, &claim, &journal],
        [&claim, &journal, &last],
        [&claim, &last, &journal],
        [&journal, &claim, &none],
        [&claim, &none, &journal],
    ];
    for (index, order) in orders.iter().enumerate() {
        let mut run = Run::default();
        order.iter().for_each(|step| step(&mut run));
        assert_eq!(run.state.series(&limit(new)).len(), 2, "order {index}");
    }
}

#[test]
fn two_meters_in_one_report_are_two_limits_though_the_journal_would_join_them() {
    let (old, new) = (Some("secondary"), Some("primary"));
    // The old one's reading tells nothing new, so the last kept of it is
    // from before the new one's first.
    let mut run = Run::begun(vec![line(old, ago(7), 41.0)]);
    let effects = run.claimed(Claim { known: Some(account(ago(5), &[(old, 41.0), (new, 42.0)])), ..claim(ago(5), 0.0) });
    assert_eq!(run.state.series(&limit(new)).len(), 1);
    let Some(Effect::Hand { portion, .. }) = effects.first() else { panic!("handed on") };
    assert_eq!(portion.moves, [], "nor is it told of as moved");
}

#[test]
fn a_session_read_back_in_parts_counts_whole() {
    let replay = |at, windows: &[(Option<&str>, f64)]| {
        let known = Known { stated_at: None, ..account(at, windows) };
        Claim { known: Some(known), replay: true, ..claim(at, 0.0) }
    };
    let mut run = Run::begun(vec![]);
    run.claimed(replay(ago(50), &[(Some("a"), 10.0)]));
    run.claimed(replay(ago(40), &[(Some("b"), 20.0)]));
    assert_eq!(run.uses(), [10.0, 20.0]);
}

#[test]
fn a_session_of_one_agent_says_nothing_against_the_replay_of_another() {
    let mut run = Run::begun(vec![]);
    run.claimed(Claim { agent: "kimi".into(), ..claim(ago(5), 90.0) });
    run.claimed(Claim { replay: true, ..claim(ago(20), 10.0) });
    assert_eq!(run.uses(), [10.0]);
}

#[test]
fn counters_that_come_without_limits_are_compared_with_all_the_same() {
    let mut run = Run::begun(vec![]);
    run.claimed(proven(ago(5), 40.0, 100.0));
    run.claimed(Claim { known: None, ..proven(ago(5), 0.0, 101.0) });
    assert_eq!(run.claimed(proven(ago(5), 40.0, 101.0)), [], "the limits it froze before that answer");
}

#[test]
fn all_of_a_proven_claim_is_as_old_as_its_answers_start() {
    let extra = |read_at| super::super::account::Extra {
        currency: "USD".into(),
        used_this_month: 1.0,
        monthly_cap: None,
        balance: None,
        read_at,
    };
    let with_extra = |api_ms| {
        let mut sent = proven(ago(90), 40.0, api_ms);
        let Some(Known { account: Account::Reported { extra: of, .. }, .. }) = &mut sent.known else { panic!("reported") };
        *of = Some(extra(ago(90)));
        sent
    };
    let mut run = Run::begun(vec![]);
    run.claimed(with_extra(100.0));
    run.claimed(with_extra(100.0 + MINUTE as f64));
    let known = &run.state.accounts[CODEX];
    let Account::Reported { extra: held, at, .. } = &known.account else { panic!("reported") };
    assert_eq!((held.as_ref(), *at, known.stated_at), (Some(&extra(ago(1))), ago(1), Some(ago(1))));
}

#[test]
fn a_move_seen_before_the_journal_was_read_reaches_the_peaks_after_it() {
    let (old, new) = (Some("secondary"), Some("primary"));
    let sent = |at, meter, used_pct| Claim { known: Some(account(at, &[(meter, used_pct)])), ..claim(at, 0.0) };
    let mut run = Run::default();
    run.claimed(sent(ago(20), old, 40.0));
    assert_eq!(run.claimed(sent(ago(10), new, 41.0)), []);
    let handed: Vec<_> = run
        .journal(Some(Journal::default()))
        .into_iter()
        .filter_map(|effect| match effect {
            Effect::Hand { portion, .. } => Some((portion.number, portion.lines.len(), !portion.moves.is_empty())),
            _ => None,
        })
        .collect();
    assert_eq!(handed, [(1, 2, true)], "once, with the lines that show it");
}

#[test]
fn a_move_whose_old_lines_have_all_aged_still_reaches_the_peaks() {
    let (old, new) = (Some("secondary"), Some("primary"));
    // Of a five-hour window a reading is kept for seven and a half hours.
    let lines = vec![line(old, ago(452), 40.0), line(old, ago(451), 41.0), line(new, ago(449), 41.0)];
    let mut run = Run::default();
    let effects = run.journal(Some(Journal { lines, torn: false }));
    let Some(Effect::Hand { portion, .. }) = effects.first() else { panic!("handed on") };
    assert_eq!(portion.lines.len(), 3);
    assert_eq!(portion.moves, [Move { from: limit(old), to: limit(new), at: ago(449) }]);
    assert_eq!(run.state.kept.reads(&limit(old)).count(), 0, "they are not kept any longer");
}

#[test]
fn a_window_a_partial_report_left_alone_is_as_old_as_its_own_reading() {
    let mut run = Run::begun(vec![]);
    run.claimed(Claim { known: Some(account(ago(50), &[(Some("a"), 10.0), (Some("b"), 20.0)])), ..claim(ago(50), 0.0) });
    let of_a_alone = Known { stated_at: None, ..account(ago(5), &[(Some("a"), 11.0)]) };
    run.claimed(Claim { known: Some(of_a_alone), ..claim(ago(5), 0.0) });
    let [agent] = &run.state.standing().unwrap().agents[..] else { panic!("one agent") };
    assert_eq!((agent.reported_at, agent.old), (ago(5), false));
    let AccountStanding::Reported { windows, .. } = &agent.account else { panic!("reported") };
    let read: Vec<_> = windows.iter().map(|window| (window.used_pct, window.read_at, window.old)).collect();
    assert_eq!(read, [(11.0, ago(5), false), (20.0, ago(50), true)]);
}

#[test]
fn a_claim_of_no_pane_counts_unless_it_needs_a_witness() {
    let mut run = Run::begun(vec![]);
    run.claimed(Claim { pane: None, ..claim(ago(5), 0.0) });
    assert!(run.state.accounts.values().any(|known| known.account.at() == ago(5)));
    run.claimed(Claim { pane: None, ..proven(ago(4), 1.0, 100.0) });
    run.claimed(Claim { pane: None, ..proven(ago(3), 2.0, 200.0) });
    assert!(run.state.accounts.values().all(|known| known.account.at() == ago(5)));
}

#[test]
fn extra_usage_a_partial_report_left_alone_is_as_old_as_its_own_reading() {
    let mut run = Run::begun(vec![]);
    let mut whole = account(ago(50), &[(Some("a"), 10.0)]);
    let Account::Reported { extra, .. } = &mut whole.account else { panic!("reported") };
    *extra = Some(super::super::account::Extra {
        currency: "USD".into(),
        used_this_month: 5.0,
        monthly_cap: None,
        balance: None,
        read_at: ago(50),
    });
    run.claimed(Claim { known: Some(whole), ..claim(ago(50), 0.0) });
    let without = Known { stated_at: None, ..account(ago(5), &[(Some("a"), 11.0)]) };
    run.claimed(Claim { known: Some(without), ..claim(ago(5), 0.0) });
    let [agent] = &run.state.standing().unwrap().agents[..] else { panic!("one agent") };
    assert_eq!((agent.reported_at, agent.old), (ago(5), false));
    let AccountStanding::Reported { extra: Some(extra), .. } = &agent.account else { panic!("with extra usage") };
    assert_eq!((extra.extra.read_at, extra.old), (ago(50), true));
}
