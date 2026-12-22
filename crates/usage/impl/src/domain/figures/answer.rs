//! The questions answered: all of them from the same rows, at one moment and
//! in one zone.

use std::collections::BTreeMap;

use keepdeck_calendar::{Day, Zone};

use super::ask::{Answer, By, Found, Question, Reply, Step, UsedWorkspace, WeekAsked};
use super::compare::compare;
use super::groups::Grouping;
use super::spans::{holds_until, spans, week, Date, Period, Span, Spans};
use super::rhythm::rhythm;
use super::state::Figures;
use super::sums::{Entry, Tally};
use super::timeline::timeline;
use crate::domain::places::Identity;

/// Groupings asked for twice are worked out once: the menu is one by
/// workspace.
type Groupings<'a> = BTreeMap<(By, Period, Option<&'a Identity>), Grouping<'a>>;

/// None past the years the calendar covers, and when nothing is asked.
pub fn answer(figures: &Figures, questions: &[Question], now: i64, zone: &Zone) -> Option<Reply> {
    let mut groupings = Groupings::new();
    let asked = questions.iter().map(|question| Asked::new(figures, question, now, zone)).collect::<Option<Vec<Asked>>>()?;
    let until = asked.iter().map(Asked::holds_until).collect::<Option<Vec<i64>>>()?.into_iter().min()?;
    let ledger_since = match figures.rows.first() {
        Some(first) => Some(Date(Day::of(first.at, zone)?)),
        None => None,
    };
    let answers = asked.iter().map(|asked| asked.answer(&mut groupings)).collect::<Option<_>>()?;
    Some(Reply { rev: figures.rev, now, holds_until: until, ledger_since, held_back: figures.held_back, answers })
}

/// A question, and the rows it is about.
struct Asked<'a> {
    figures: &'a Figures,
    question: &'a Question,
    now: i64,
    zone: &'a Zone,
    period: Period,
    scope: Option<&'a Identity>,
    spans: Spans,
}

impl<'a> Asked<'a> {
    fn new(figures: &'a Figures, question: &'a Question, now: i64, zone: &'a Zone) -> Option<Asked<'a>> {
        let (period, scope) = match question {
            Question::Totals { span, scope, .. } | Question::Groups { span, scope, .. } | Question::Timeline { span, scope, .. } => (*span, scope.as_ref()),
            Question::Rhythm { span, .. } | Question::Menu { span, .. } => (*span, None),
        };
        // Everything there is of a workspace begins with its own first row.
        let began = in_scope(&figures.rows, scope).next().map(|row| row.at);
        let spans = spans(period, now, began, zone)?;
        Some(Asked { figures, question, now, zone, period, scope, spans })
    }

    /// The rows in scope that happened in `span`.
    fn rows(&self, span: Span) -> impl Iterator<Item = &'a Entry> + use<'a> {
        let rows = &self.figures.rows;
        let from = rows.partition_point(|row| row.at < span.from);
        let to = rows.partition_point(|row| row.at <= span.to);
        in_scope(rows.get(from..to).unwrap_or_default(), self.scope)
    }

    fn grouping<'g>(&self, by: By, groupings: &'g mut Groupings<'a>) -> &'g Grouping<'a> {
        groupings.entry((by, self.period, self.scope)).or_insert_with(|| Grouping::of(by, self.rows(self.spans.current)))
    }

    fn holds_until(&self) -> Option<i64> {
        let compares = matches!(self.question, Question::Totals { compare: true, .. });
        let hourly = self.period == Period::Today || matches!(self.question, Question::Timeline { step: Step::Hour, .. });
        let spans_at = |at| {
            let spans = spans(self.period, at, Some(self.spans.current.from), self.zone)?;
            Some(Spans { prior: spans.prior.filter(|_| compares), ..spans })
        };
        holds_until(self.now, spans_at, hourly, in_scope(&self.figures.rows, self.scope).map(|row| row.at), self.zone)
    }

    fn answer(&self, groupings: &mut Groupings<'a>) -> Option<Answer> {
        let Spans { current, prior } = self.spans;
        let found = match self.question {
            Question::Totals { measure, compare: compares, .. } => {
                let now = Tally::of(self.rows(current));
                let began = self.figures.rows.first().map(|row| row.at);
                let before = || prior.map(|prior| Tally::of(self.rows(prior))).unwrap_or_default();
                let comparison = compares.then(|| compare(*measure, &self.spans, began, &now, &before()));
                Found::Totals { sum: now.sum(), comparison }
            }
            Question::Groups { by, measure, list, .. } => {
                let (groups, rest) = self.grouping(*by, groupings).listed(*measure, *list, |identity| self.workspace(identity))?;
                Found::Groups { groups, rest }
            }
            Question::Timeline { step, measure, .. } => {
                Found::Timeline { steps: timeline(*step, current, *measure, self.rows(current), self.zone)? }
            }
            Question::Rhythm { measure, .. } => Found::Rhythm(rhythm(*measure, self.rows(current), self.zone)?),
            Question::Menu { measure, .. } => {
                let grouping = self.grouping(By::Workspace, groupings);
                let workspaces = grouping.menu(*measure, |identity| self.workspace(identity))?;
                Found::Menu { workspaces, sum: grouping.whole().sum() }
            }
        };
        let week = match self.period {
            Period::Week { of } => Some(self.week(of)?),
            _ => None,
        };
        Some(Answer {
            question: self.question.clone(),
            first: Date(Day::of(current.from, self.zone)?),
            last: Date(Day::of(current.to, self.zone)?),
            week,
            used: self.rows(current).next().is_some(),
            found,
        })
    }

    fn week(&self, of: Option<Date>) -> Option<WeekAsked> {
        let week = week(of, self.now, self.zone)?;
        let older = self.figures.rows.first().is_some_and(|row| row.at < self.spans.current.from);
        let before = if older { Some(Date(week.before()?)) } else { None };
        Some(WeekAsked { monday: Date(week.monday), over: week.over, before })
    }

    fn workspace(&self, identity: &Identity) -> Option<UsedWorkspace> {
        let known = self.figures.workspaces.known().get(identity)?;
        let day = |at: f64| Day::of(at as i64, self.zone).map(Date);
        Some(UsedWorkspace {
            identity: identity.clone(),
            name: known.name.clone(),
            folder: known.folder.clone(),
            first: day(known.first_used)?,
            last: day(known.last_used)?,
        })
    }
}

fn in_scope<'a>(rows: &'a [Entry], scope: Option<&'a Identity>) -> impl Iterator<Item = &'a Entry> + Clone + use<'a> {
    rows.iter().filter(move |row| scope.is_none_or(|scope| *row.workspace == *scope))
}

#[cfg(test)]
mod tests {
    use super::super::ask::{Group, GroupOf, List};
    use super::super::compare::Comparison;
    use super::super::sums::fixtures::{agent, entry, tokens, unpriced, workspace};
    use super::super::sums::Measure;
    use super::*;
    use crate::domain::model::Place;
    use crate::domain::places::Workspaces;
    use keepdeck_calendar::Clock;

    const MINUTE: i64 = 60_000;
    const DAY: i64 = 24 * 60 * MINUTE;
    const WEEK: Period = Period::Last { days: 7 };

    fn utc() -> Zone {
        Zone::named("UTC").unwrap()
    }

    /// In December 2026.
    fn at(day: i8, hour: i8, minute: i8) -> i64 {
        Day::new(2026, 12, day).unwrap().at(Clock::new(hour, minute).unwrap(), &utc()).unwrap()
    }

    fn now() -> i64 {
        at(22, 14, 50)
    }

    fn used(at: i64, count: f64) -> Entry {
        entry(at, "s", tokens(count, 0.0, 0.0, 0.0))
    }

    fn figures(mut rows: Vec<Entry>) -> Figures {
        rows.sort_by_key(|row| row.at);
        let place = |row: &Entry| {
            let Identity::Token { id } = &*row.workspace else { panic!("not a token") };
            let (workspace_name, workspace_cwd) = (format!("{id} by name"), "/r".to_string());
            Place { workspace_id: id.clone(), workspace_name, workspace_cwd, pane_id: "p".into(), pane_name: "claude".into(), worktree: None, team: None }
        };
        let places: Vec<(Place, f64)> = rows.iter().map(|row| (place(row), row.at as f64)).collect();
        let workspaces = Workspaces::of(places.iter().map(|(place, at)| (place, *at)), 0.0, now() as f64);
        Figures { rows, workspaces, rev: 7, held_back: 2 }
    }

    fn of(id: &str) -> Option<Identity> {
        Some(Identity::Token { id: id.into() })
    }

    fn totals(span: Period, scope: Option<Identity>) -> Question {
        Question::Totals { span, scope, measure: Measure::Tokens, compare: true }
    }

    fn days(span: Period, scope: Option<Identity>) -> Question {
        Question::Timeline { step: Step::Day, span, scope, measure: Measure::Tokens }
    }

    fn asked(figures: &Figures, question: Question) -> Answer {
        answer(figures, &[question], now(), &utc()).unwrap().answers.remove(0)
    }

    fn comparison(answer: Answer) -> Comparison {
        match answer.found {
            Found::Totals { comparison, .. } => comparison.unwrap(),
            other => panic!("{other:?}"),
        }
    }

    fn date(day: i8) -> Date {
        Date(Day::new(2026, 12, day).unwrap())
    }

    #[test]
    fn a_reply_answers_every_question_from_one_state_at_one_moment() {
        let figures = figures(vec![used(at(10, 9, 0), 1.0), used(at(17, 9, 0), 2.0), used(now(), 4.0)]);
        let questions = [totals(WEEK, None), days(Period::Today, None)];
        let reply = answer(&figures, &questions, now(), &utc()).unwrap();
        assert_eq!((reply.rev, reply.now, reply.held_back, reply.ledger_since), (7, now(), 2, Some(date(10))));
        assert_eq!(reply.holds_until, at(22, 15, 0), "the earliest of all of them");
        assert_eq!(reply.answers.iter().map(|answer| answer.question.clone()).collect::<Vec<_>>(), questions);
        assert_eq!(reply.answers.iter().map(|answer| (answer.first, answer.last)).collect::<Vec<_>>(), [(date(16), date(22)), (date(22), date(22))]);
        let Found::Totals { sum, .. } = &reply.answers[0].found else { panic!() };
        assert_eq!(sum.tokens, 6.0);
        assert_eq!(answer(&figures, &[], now(), &utc()), None);
    }

    #[test]
    fn only_the_workspace_asked_for_counts() {
        let rows = vec![workspace("ws-a", used(at(9, 0, 0), 9.0)), workspace("ws-a", used(at(20, 9, 0), 1.0)), workspace("ws-b", used(at(21, 9, 0), 2.0))];
        let figures = figures(rows);
        let tokens = |scope| match asked(&figures, totals(WEEK, scope)).found {
            Found::Totals { sum, .. } => sum.tokens,
            other => panic!("{other:?}"),
        };
        assert_eq!((tokens(None), tokens(of("ws-a")), tokens(of("ws-b")), tokens(of("ws-c"))), (3.0, 1.0, 2.0, 0.0));
        assert!(!asked(&figures, totals(Period::Today, of("ws-a"))).used);
        assert!(!asked(&figures, totals(WEEK, of("ws-c"))).used);
        assert!(asked(&figures, totals(WEEK, of("ws-b"))).used);
        assert!(asked(&self::figures(vec![used(now(), 0.0)]), totals(Period::Today, None)).used, "a row that counted nothing is some");
    }

    /// Its own beginning is not the ledger's: that alone means that usage may
    /// be missing.
    #[test]
    fn a_ledger_too_young_to_compare_is_told_by_its_first_row_whoevers_it_is() {
        for (period, first) in [(Period::Today, 21), (WEEK, 9)] {
            let mine = [used(at(14, 9, 0), 2.0), used(at(21, 9, 0), 2.0), used(at(22, 9, 0), 1.0)];
            let begun = |began: i64| {
                let mine = mine.iter().filter(|row| row.at > began).cloned();
                comparison(asked(&figures(std::iter::once(workspace("ws-b", used(began, 1.0))).chain(mine).collect()), totals(period, of("ws-a"))))
            };
            assert!(matches!(begun(at(first, 0, 0)), Comparison::Changed { .. }), "{period:?}: at its very start");
            assert_eq!(begun(at(first, 0, 1)), Comparison::LedgerTooYoung, "{period:?}");
        }
        let month = Period::Last { days: 30 };
        assert_eq!(comparison(asked(&figures(vec![used(at(1, 0, 0), 1.0), used(now(), 1.0)]), totals(month, None))), Comparison::LedgerTooYoung);
        let old = figures(vec![used(at(1, 0, 0) - 200 * DAY, 1.0), used(at(1, 0, 0) - 20 * DAY, 1.0), used(now(), 1.0)]);
        assert_eq!(comparison(asked(&old, totals(month, None))), Comparison::Changed { by: 0.0 });
        assert_eq!(comparison(asked(&old, totals(Period::Last { days: 90 }, None))), Comparison::NothingBefore);
    }

    fn this_week() -> Period {
        Period::Week { of: None }
    }

    #[test]
    fn a_week_is_compared_only_if_all_of_the_one_before_was_booked() {
        let begun = |began: i64| {
            let rows = vec![used(began, 1.0), used(at(17, 9, 0), 1.0), used(at(21, 9, 0), 3.0)];
            comparison(asked(&figures(rows), totals(this_week(), None)))
        };
        assert_eq!(begun(at(16, 0, 0)), Comparison::LedgerTooYoung, "it begins in the middle of it");
        assert_eq!(begun(at(14, 0, 1)), Comparison::LedgerTooYoung);
        assert_eq!(begun(at(14, 0, 0)), Comparison::Changed { by: 2.0 }, "up to Tuesday at this time");
    }

    #[test]
    fn a_week_says_which_it_is_and_whether_there_is_one_before_it() {
        let told = |rows: &[Entry], of: Option<i8>| {
            let answer = asked(&figures(rows.to_vec()), totals(Period::Week { of: of.map(date) }, None));
            let week = answer.week.expect("a week was asked for");
            (week.monday, week.over, week.before, answer.first, answer.last)
        };
        // Its first row is of Wednesday the 9th.
        let rows = [used(at(9, 9, 0), 1.0), used(now(), 1.0)];
        assert_eq!(told(&rows, None), (date(21), false, Some(date(14)), date(21), date(22)));
        assert_eq!(told(&rows, Some(14)), (date(14), true, Some(date(7)), date(14), date(20)), "an empty week is one too");
        assert_eq!(told(&rows, Some(7)), (date(7), true, None, date(7), date(13)), "to the week of the first row and no further");
        assert_eq!(told(&[], None).2, None);
        assert_eq!(told(&[used(at(23, 9, 0), 1.0)], None).2, None, "a row dated ahead");
        assert_eq!(told(&[used(at(21, 0, 0), 1.0)], None).2, None);
        assert_eq!(told(&[used(at(21, 0, 0) - 1, 1.0)], None).2, Some(date(14)));
        assert_eq!(asked(&figures(rows.to_vec()), totals(WEEK, None)).week, None, "seven days are no week of the calendar");
    }

    #[test]
    fn the_rhythm_is_that_of_the_week_asked_for() {
        let figures = figures(vec![used(at(20, 9, 0), 9.0), workspace("ws-b", used(at(21, 9, 0), 1.0)), used(at(22, 9, 0), 2.0), used(at(23, 9, 0), 9.0)]);
        let answer = asked(&figures, Question::Rhythm { span: this_week(), measure: Measure::Tokens });
        let Found::Rhythm(rhythm) = answer.found else { panic!() };
        assert_eq!(rhythm.weekdays.iter().map(|sum| sum.tokens).collect::<Vec<_>>(), [1.0, 2.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
        assert_eq!((rhythm.hours[9].tokens, rhythm.busiest.map(|busiest| busiest.day)), (3.0, Some(date(22))));
    }

    #[test]
    fn weeks_of_days_have_each_day_once_also_where_the_clock_changes() {
        let berlin = Zone::named("Europe/Berlin").unwrap();
        for (today, changed, first, count) in [((2026, 12, 22), (2026, 10, 25), (2026, 8, 24), 121), ((2027, 4, 4), (2027, 3, 28), (2026, 11, 30), 126)] {
            let day = |(year, month, day)| Day::new(year, month, day).unwrap();
            let local = |day: Day, hour| day.at(Clock::new(hour, 30).unwrap(), &berlin).unwrap();
            let rows = vec![used(local(day(changed), 0), 1.0), used(local(day(changed), 23), 2.0)];
            let question = days(Period::Weeks { count: 18 }, None);
            let answer = answer(&figures(rows), &[question], local(day(today), 12), &berlin).unwrap().answers.remove(0);
            let Found::Timeline { steps } = answer.found else { panic!() };
            let told: Vec<Day> = steps.iter().map(|step| step.day.0).collect();
            let each: Vec<Day> = (0..count).map(|later| day(first).plus(later).unwrap()).collect();
            assert_eq!(told, each);
            assert_eq!((told.last(), answer.week), (Some(&day(today)), None));
            let used: Vec<_> = steps.iter().filter(|step| step.sum.tokens > 0.0).map(|step| (step.day.0, step.sum.tokens)).collect();
            assert_eq!(used, [(day(changed), 3.0)]);
        }
    }

    #[test]
    fn everything_of_a_workspace_begins_with_its_own_first_row() {
        let figures = figures(vec![workspace("ws-b", used(at(1, 9, 0), 1.0)), workspace("ws-a", used(at(20, 9, 0), 1.0))]);
        let told = |scope| {
            let answer = asked(&figures, days(Period::All, scope));
            let Found::Timeline { steps } = answer.found else { panic!() };
            (answer.first, steps.first().unwrap().day, steps.len())
        };
        assert_eq!(told(of("ws-a")), (date(20), date(20), 3));
        assert_eq!(told(None), (date(1), date(1), 22));
        assert_eq!(told(of("ws-c")), (date(22), date(22), 1), "of nothing there is today");
    }

    #[test]
    fn a_workspace_tells_when_it_was_used_over_the_whole_ledger() {
        let figures = figures(vec![workspace("ws-a", used(at(3, 9, 0), 9.0)), workspace("ws-a", used(at(21, 9, 0), 1.0)), workspace("ws-b", used(at(22, 9, 0), 3.0))]);
        let question = Question::Groups { by: By::Workspace, span: Period::Last { days: 3 }, scope: None, measure: Measure::Tokens, list: List::Every };
        let Found::Groups { groups, rest: None } = asked(&figures, question).found else { panic!() };
        let told = |group: &Group| match &group.of {
            GroupOf::Workspace(of) => (of.name.clone(), of.folder.clone(), of.first, of.last, group.sum.tokens),
            other => panic!("{other:?}"),
        };
        let a = ("ws-a by name".to_string(), "/r".to_string(), date(3), date(21), 1.0);
        let b = ("ws-b by name".to_string(), "/r".to_string(), date(22), date(22), 3.0);
        assert_eq!(groups.iter().map(told).collect::<Vec<_>>(), [b, a]);
    }

    #[test]
    fn the_menu_has_every_workspace_used_and_what_they_spent_together() {
        let figures = figures(vec![
            workspace("ws-a", used(at(20, 9, 0), 1_000.0)),
            workspace("ws-b", used(at(21, 9, 0), 3_000.0)),
            workspace("ws-c", unpriced(at(21, 9, 0), "s", tokens(9_000.0, 0.0, 0.0, 0.0))),
            workspace("ws-d", used(at(1, 9, 0), 1.0)),
        ]);
        let menu = |measure| {
            let Found::Menu { workspaces, sum } = asked(&figures, Question::Menu { span: WEEK, measure }).found else { panic!() };
            (workspaces.into_iter().map(|line| (line.workspace.name, line.sum, line.share)).collect::<Vec<_>>(), sum)
        };
        let (lines, sum) = menu(Measure::Spend);
        let spent = |id: &str, cost, share| (format!("ws-{id} by name"), cost, share);
        let told: Vec<_> = lines.into_iter().map(|(name, sum, share)| (name, sum.all.cost_usd, share)).collect();
        assert_eq!(told, [spent("b", Some(3.0), Some(0.75)), spent("a", Some(1.0), Some(0.25)), spent("c", None, None)]);
        assert_eq!((sum.all.cost_usd, sum.all.unpriced), (Some(4.0), 9_000.0), "it says that it is not all of the money");
        let (lines, sum) = menu(Measure::Tokens);
        assert_eq!((lines[0].0.as_str(), lines.len(), sum.tokens), ("ws-c by name", 3, 13_000.0));
    }

    /// A grouping is worked out once for all who ask for it, but never for
    /// another workspace, period or grouping.
    #[test]
    fn what_was_worked_out_for_one_question_is_not_the_answer_to_another() {
        let figures = figures(vec![workspace("ws-a", used(at(20, 9, 0), 1.0)), workspace("ws-b", agent("codex", used(at(22, 9, 0), 3.0)))]);
        let groups = |by, span, scope| Question::Groups { by, span, scope, measure: Measure::Tokens, list: List::Every };
        let questions = [
            groups(By::Agent, WEEK, None),
            groups(By::Agent, WEEK, of("ws-a")),
            groups(By::Agent, Period::Today, None),
            groups(By::Workspace, WEEK, None),
            Question::Menu { span: Period::Today, measure: Measure::Tokens },
            Question::Menu { span: WEEK, measure: Measure::Spend },
        ];
        let together = answer(&figures, &questions, now(), &utc()).unwrap().answers;
        let alone: Vec<Answer> = questions.iter().map(|question| asked(&figures, question.clone())).collect();
        assert_eq!(together, alone);
    }

    #[test]
    fn an_answer_holds_as_long_as_what_it_tells() {
        let until = |rows: Vec<Entry>, question| answer(&figures(rows), &[question], now(), &utc()).unwrap().holds_until;
        // Yesterday at 14:55 comes into what today is compared with.
        let rows = || vec![used(at(1, 0, 0), 1.0), workspace("ws-b", used(at(21, 14, 55), 1.0)), used(now(), 1.0)];
        assert_eq!(until(rows(), totals(Period::Today, None)), at(22, 14, 55));
        assert_eq!(until(rows(), totals(Period::Today, of("ws-a"))), at(22, 15, 0), "it is another workspace's");
        assert_eq!(until(rows(), days(Period::Today, None)), at(22, 15, 0), "it compares nothing");
        assert_eq!(until(rows(), days(WEEK, None)), at(23, 0, 0));
        let hours = Question::Timeline { step: Step::Hour, span: WEEK, scope: None, measure: Measure::Tokens };
        assert_eq!(until(rows(), hours), at(22, 15, 0), "its last hour is not over");
        let ahead = [rows(), vec![used(now() + 2 * MINUTE, 1.0)]].concat();
        assert_eq!(until(ahead, days(WEEK, None)), now() + 2 * MINUTE, "a clock ahead of ours");
    }

    #[test]
    fn a_ledger_with_nothing_in_it_answers_too() {
        let empty = figures(Vec::new());
        let reply = answer(&empty, &[totals(WEEK, None), days(Period::All, None)], now(), &utc()).unwrap();
        assert_eq!((reply.ledger_since, reply.answers.iter().any(|answer| answer.used)), (None, false));
        assert_eq!(comparison(reply.answers[0].clone()), Comparison::NoUsage);
    }
}
