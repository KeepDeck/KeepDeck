//! The alarms' rules on plain `update`, one test per rule.

use super::*;
use crate::domain::reading::Filed;
use crate::domain::series::Read;

const NOW: i64 = 1_797_206_400_000;
const MIN: i64 = 60_000;
/// When the five hours at hand end.
const RESET: i64 = NOW + 155 * MIN;
const NEXT_RESET: i64 = RESET + 300 * MIN;

const CRITICAL: Forecast = Forecast::Out { out_at: NOW + 12 * MIN, urgency: Urgency::Critical };
const WARN: Forecast = Forecast::Out { out_at: NOW + 80 * MIN, urgency: Urgency::Warn };
const CLOSE: Forecast = Forecast::Out { out_at: RESET - MIN, urgency: Urgency::TooClose };
const LASTS: Forecast = Forecast::Lasts { out_at: RESET + MIN, end_pct: 99.0 };

fn limit(agent: &str) -> LimitWindow {
    LimitWindow { agent: agent.into(), length_ms: Some(300 * MIN), scope: None, filed: Filed::Position(0) }
}

fn read(used_pct: f64, at: i64, resets_at: i64) -> Read {
    Read { used_pct, at, flight_ms: Some(0), resets_at: Some(resets_at) }
}

fn judged(agent: &str, read: Read, forecast: Forecast) -> Judged {
    Judged { limit: limit(agent), read, forecast }
}

#[derive(Default)]
struct Run {
    state: State,
}

impl Run {
    fn send(&mut self, event: Event) -> Vec<(u64, Notice)> {
        let next = update(&self.state, event);
        self.state = next.state.unwrap_or_else(|| self.state.clone());
        next.effects.into_iter().map(|Effect::Announce { attempt, notice }| (attempt, notice)).collect()
    }

    fn judge(&mut self, limits: Vec<Judged>) -> Vec<(u64, Notice)> {
        self.send(Event::Judged(Judgement { at: NOW, limits }))
    }

    /// Judge claude's window alone, and say how many alarms that sounds.
    fn claude(&mut self, read: Read, forecast: Forecast) -> usize {
        self.judge(vec![judged("claude", read, forecast)]).len()
    }

    /// The alarm has sounded, for the window at 88%.
    fn sounded() -> Run {
        let mut run = Run::default();
        assert_eq!(run.claude(read(88.0, NOW, RESET), CRITICAL), 1);
        run
    }
}

#[test]
fn an_alarm_sounds_once_and_says_what_it_is_for() {
    let mut run = Run::default();
    let notices = run.judge(vec![judged("claude", read(88.0, NOW - MIN, RESET), CRITICAL)]);
    let notice = Notice { limit: limit("claude"), out_at: NOW + 12 * MIN, resets_at: Some(RESET), judged_at: NOW };
    assert_eq!(notices, [(0, notice)]);
    assert_eq!(run.claude(read(89.0, NOW, RESET), CRITICAL), 0);
}

#[test]
fn only_a_critical_forecast_sounds_it() {
    for quiet in [WARN, CLOSE, LASTS, Forecast::Idle, Forecast::Unknown, Forecast::Contradictory] {
        let mut run = Run::default();
        assert_eq!(run.claude(read(88.0, NOW, RESET), quiet), 0);
        assert_eq!(run.state, State::default(), "{quiet:?}");
    }
}

#[test]
fn easing_off_or_not_knowing_is_no_recovery() {
    for between in [WARN, CLOSE, Forecast::Unknown, Forecast::Contradictory] {
        let mut run = Run::sounded();
        run.claude(read(88.0, NOW, RESET), between);
        assert_eq!(run.claude(read(88.0, NOW, RESET), CRITICAL), 0, "{between:?}");
    }
}

#[test]
fn a_pace_that_lasts_or_stops_is_one() {
    for between in [LASTS, Forecast::Idle] {
        let mut run = Run::sounded();
        run.claude(read(88.0, NOW, RESET), between);
        assert_eq!(run.claude(read(88.0, NOW, RESET), CRITICAL), 1, "{between:?}");
    }
}

#[test]
fn the_next_run_sounds_its_own() {
    assert_eq!(Run::sounded().claude(read(88.0, RESET + 15 * MIN, NEXT_RESET), CRITICAL), 1);
    // Turned over while not critical, it is as if nothing had sounded.
    let mut run = Run::sounded();
    run.claude(read(70.0, RESET + 5 * MIN, NEXT_RESET), WARN);
    assert_eq!(run.state.told.len(), 0);
}

#[test]
fn a_reset_corrected_before_it_came_is_the_same_run() {
    // Judged long after, but read before: the reading's time is what counts.
    assert_eq!(Run::sounded().claude(read(88.0, RESET - 30_000, NEXT_RESET), CRITICAL), 0);
    assert_eq!(Run::sounded().claude(read(94.0, NOW, RESET + 90 * MIN), CRITICAL), 0);
}

#[test]
fn a_window_refilled_before_its_reset_sounds_its_own() {
    // The new one is judged for the first time when it runs out itself.
    assert_eq!(Run::sounded().claude(read(82.0, NOW, NEXT_RESET), CRITICAL), 1);
    // Judged before that, it had already made the old one forgotten.
    let mut run = Run::sounded();
    run.claude(read(0.0, NOW, NEXT_RESET), Forecast::Unknown);
    assert_eq!(run.state.told.len(), 0);
    assert_eq!(run.claude(read(95.0, NOW, NEXT_RESET), CRITICAL), 1);
}

#[test]
fn a_fall_counts_from_five_points_and_only_where_the_reset_does_not_tell() {
    let crossed = |used_pct| Read { flight_ms: Some(7_000), ..read(used_pct, RESET - 5_000, NEXT_RESET) };
    assert_eq!(Run::sounded().claude(crossed(83.0), CRITICAL), 0);
    assert_eq!(Run::sounded().claude(crossed(82.9), CRITICAL), 1);
    assert_eq!(Run::sounded().claude(read(60.0, NOW, RESET), CRITICAL), 0, "one bad figure under the same reset");
    let endless = |used_pct| Read { resets_at: None, ..read(used_pct, NOW, 0) };
    let mut plan = Run::default();
    assert_eq!(plan.claude(endless(90.0), CRITICAL), 1);
    assert_eq!(plan.claude(endless(40.0), CRITICAL), 1, "topped up");
}

#[test]
fn small_steps_never_add_up_to_a_new_run() {
    let mut run = Run::default();
    for step in 0..20 {
        let endless = Read { resets_at: None, ..read(88.0 - f64::from(step), NOW, 0) };
        let told = if step == 0 { 1 } else { 0 };
        assert_eq!(run.claude(endless, if step % 2 == 0 { CRITICAL } else { WARN }), told, "step {step}");
    }
    let mut run = Run::sounded();
    for step in 1..=10 {
        // Half a minute at a time, past the old reset in the end.
        assert_eq!(run.claude(read(88.0, RESET + 10 * MIN, RESET + step * 30_000), CRITICAL), 0);
    }
}

#[test]
fn a_limit_no_longer_judged_is_forgotten() {
    let mut run = Run::sounded();
    run.judge(vec![judged("codex", read(10.0, NOW, RESET), LASTS)]);
    assert_eq!(run.claude(read(88.0, NOW, RESET), CRITICAL), 1);
}

#[test]
fn limits_sound_apart() {
    let mut run = Run::sounded();
    let both = run.judge(vec![judged("claude", read(88.0, NOW, RESET), CRITICAL), judged("codex", read(95.0, NOW, RESET), CRITICAL)]);
    let agents: Vec<_> = both.iter().map(|(attempt, notice)| (*attempt, notice.limit.agent.as_str())).collect();
    assert_eq!(agents, [(1, "codex")]);
}

#[test]
fn a_late_refusal_does_not_silence_or_repeat_another_notice() {
    let mut run = Run::sounded();
    assert_eq!(run.claude(read(88.0, RESET + 15 * MIN, NEXT_RESET), CRITICAL), 1, "the next run's own");
    run.send(Event::Announced { attempt: 0, shown: false });
    assert_eq!(run.claude(read(89.0, RESET + 16 * MIN, NEXT_RESET), CRITICAL), 0);
}

#[test]
fn a_notice_nobody_answered_for_was_not_shown_and_one_shown_stays_so() {
    /// What the notices wait for, each with its seconds.
    fn waits(run: &Run) -> Vec<(u64, Event)> {
        let time = |work| match work {
            keepdeck_fsm::Work::After(lasts, event) => Some((lasts.as_secs(), event)),
            keepdeck_fsm::Work::Run(_) => None,
        };
        work(&run.state).into_iter().filter_map(time).collect()
    }
    let missed = Event::Announced { attempt: 0, shown: false };
    let mut run = Run::sounded();
    assert_eq!(waits(&run), [(10, missed.clone())]);
    run.send(missed.clone());
    assert_eq!(run.claude(read(88.0, NOW, RESET), CRITICAL), 1, "tried again");
    let mut run = Run::sounded();
    run.send(Event::Announced { attempt: 0, shown: true });
    assert_eq!(waits(&run), []);
    run.send(missed);
    assert_eq!(run.claude(read(88.0, NOW, RESET), CRITICAL), 0, "it was shown");
}
