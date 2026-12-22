//! The questions answered: all of them from the same rows, at one moment and
//! in one zone.

use std::collections::BTreeMap;
use std::sync::Arc;

use keepdeck_calendar::{Day, Zone};

use super::ask::{Answer, By, Found, GroupKey, Question, Reply, Step, WeekAsked};
use super::compare::{compare, is_comparable};
use super::groups::{Before, Grouping};
use super::known::Known;
use super::spans::{holds_until, spans, week, Date, Period, Span, Spans};
use super::rhythm::rhythm;
use super::state::Figures;
use super::streak::streak;
use super::sums::{Entry, Tally};
use super::timeline::timeline;
use super::window::{self, Overcounted};
use crate::domain::awards::standing::Awards;
use crate::domain::places::Identity;

/// What several questions need, worked out once for all of them.
struct Shared<'a> {
    known: Known<'a>,
    /// The menu is a grouping by workspace too.
    groupings: BTreeMap<Of<'a>, Arc<Grouping<'a>>>,
}

/// What a grouping is of.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Of<'a> {
    by: By,
    within: Option<&'a GroupKey>,
    period: Option<Period>,
    scope: Option<&'a Identity>,
    /// Of the time before.
    prior: bool,
}

/// What a state of the figures has beside the ledger's rows.
#[derive(Clone, Debug, Default)]
pub struct Beside {
    /// Of the whole state, higher in every later one.
    pub rev: u64,
    /// What the rows count too much for the windows asked about.
    pub over: Overcounted,
    /// When an agent reported, in the order it happened; none while that is
    /// not read.
    pub reports: Option<Vec<i64>>,
    /// None while it is not read what was won, or nothing was measured yet.
    pub awards: Option<Awards>,
}

/// None past the years the calendar covers, and when nothing is asked.
pub fn answer(figures: &Figures, questions: &[Question], beside: &Beside, now: i64, zone: &Zone) -> Option<Reply> {
    let mut shared = Shared { known: Known::of(figures, zone), groupings: BTreeMap::new() };
    let asked = questions.iter().map(|question| Asked::new(figures, question, beside, now, zone)).collect::<Option<Vec<Asked>>>()?;
    let until = asked.iter().map(Asked::holds_until).collect::<Option<Vec<i64>>>()?.into_iter().min()?;
    let ledger_since = match figures.rows.first() {
        Some(first) => Some(Date(Day::of(first.at, zone)?)),
        None => None,
    };
    let answers = asked.iter().map(|asked| asked.answer(&mut shared)).collect::<Option<_>>()?;
    Some(Reply { rev: beside.rev, now, holds_until: until, ledger_since, held_back: figures.held_back, answers })
}

/// A question, and the rows it is about.
struct Asked<'a> {
    figures: &'a Figures,
    question: &'a Question,
    beside: &'a Beside,
    now: i64,
    zone: &'a Zone,
    /// None for the window of a limit.
    period: Option<Period>,
    whose: Whose<'a>,
    spans: Spans,
}

impl<'a> Asked<'a> {
    fn new(figures: &'a Figures, question: &'a Question, beside: &'a Beside, now: i64, zone: &'a Zone) -> Option<Asked<'a>> {
        let asked = |period, whose, spans| Asked { figures, question, beside, now, zone, period, whose, spans };
        let (period, scope) = match question {
            Question::Totals { span, scope, .. } | Question::Groups { span, scope, .. } | Question::Timeline { span, scope, .. } => (*span, scope.as_ref()),
            Question::Rhythm { span, .. } | Question::Menu { span, .. } => (*span, None),
            Question::Streak | Question::Awards => (Period::All, None),
            Question::Window(window) => {
                let whose = Whose { agent: Some(&window.agent), ..Whose::default() };
                return Some(asked(None, whose, Spans { current: window.so_far(now), prior: None }));
            }
        };
        let whose = Whose { scope, ..Whose::default() };
        // Everything there is of a workspace begins with its own first row.
        let began = whose.rows(&figures.rows).next().map(|row| row.at);
        Some(asked(Some(period), whose, spans(period, now, began, zone)?))
    }

    /// The rows it is about that happened in `span`.
    fn rows(&self, span: Span) -> impl Iterator<Item = &'a Entry> + use<'a> {
        let rows = &self.figures.rows;
        let from = rows.partition_point(|row| row.at < span.from);
        let to = rows.partition_point(|row| row.at <= span.to);
        self.whose.rows(rows.get(from..to).unwrap_or_default())
    }

    fn grouping(&self, by: By, within: Option<&'a GroupKey>, prior: bool, shared: &mut Shared<'a>) -> Arc<Grouping<'a>> {
        let of = Of { by, within, period: self.period, scope: self.whose.scope, prior };
        let known = &shared.known;
        let work_out = || {
            let span = if prior { self.spans.prior } else { Some(self.spans.current) };
            let rows = span.into_iter().flat_map(|span| self.rows(span));
            Arc::new(Grouping::of(by, rows.filter(|row| within.is_none_or(|within| within.holds(row, known))), known))
        };
        Arc::clone(shared.groupings.entry(of).or_insert_with(work_out))
    }

    /// When the ledger's first row happened, whoever's.
    fn began(&self) -> Option<i64> {
        self.figures.rows.first().map(|row| row.at)
    }

    /// The day since when usage is booked per model, if some of what was
    /// asked for is older.
    fn per_model_since(&self) -> Option<i64> {
        let first = self.rows(self.spans.current).next()?;
        self.figures.per_model_since.filter(|since| first.at < *since)
    }

    fn holds_until(&self) -> Option<i64> {
        let compares = matches!(self.question, Question::Totals { compare: true, .. } | Question::Groups { compare: true, .. });
        let (hourly, begins) = match self.question {
            Question::Timeline { step, .. } => (*step == Step::Hour, None),
            Question::Window(window) => (window.step() == Step::Hour, Some(window.from)),
            _ => (false, None),
        };
        let spans_at = |at| match self.period {
            Some(period) => {
                let spans = spans(period, at, Some(self.spans.current.from), self.zone)?;
                Some(Spans { prior: spans.prior.filter(|_| compares), ..spans })
            }
            None => Some(self.spans),
        };
        let moments = self.whose.rows(&self.figures.rows).map(|row| row.at).chain(begins);
        holds_until(self.now, spans_at, hourly || self.period == Some(Period::Today), moments, self.zone)
    }

    fn answer(&self, shared: &mut Shared<'a>) -> Option<Answer> {
        let Spans { current, prior } = self.spans;
        let found = match self.question {
            Question::Totals { measure, compare: compares, .. } => {
                let now = Tally::of(self.rows(current));
                let before = || prior.map(|prior| Tally::of(self.rows(prior))).unwrap_or_default();
                let comparison = compares.then(|| compare(*measure, &self.spans, self.began(), &now, &before()));
                Found::Totals { sum: now.sum(), comparison }
            }
            Question::Groups { by, within, measure, list, compare: compares, .. } => {
                let within = within.as_ref();
                let grouping = self.grouping(*by, within, false, shared);
                let earlier = compares.then(|| self.grouping(*by, within, true, shared));
                let before = earlier.as_deref().map(|groups| Before { spans: &self.spans, began: self.began(), groups });
                let (groups, rest) = grouping.listed(*measure, *list, &shared.known, before)?;
                let per_model_since = match self.per_model_since().filter(|_| *by == By::Model) {
                    Some(since) => Some(shared.known.date(since)?),
                    None => None,
                };
                Found::Groups {
                    groups,
                    rest,
                    comparable: is_comparable(&self.spans, self.began()),
                    per_model_since,
                    some_inferred: *by == By::Team && grouping.has_inferred(),
                }
            }
            Question::Timeline { step, measure, .. } => {
                Found::Timeline { steps: timeline(*step, current, *measure, self.rows(current), self.zone)? }
            }
            Question::Rhythm { measure, .. } => Found::Rhythm(rhythm(*measure, self.rows(current), self.zone)?),
            Question::Window(window) => {
                let steps = window::steps(window, self.now, self.rows(current), &self.beside.over, self.zone)?;
                Found::Window { step: window.step(), steps }
            }
            Question::Menu { measure, .. } => {
                let grouping = self.grouping(By::Workspace, None, false, shared);
                let workspaces = grouping.menu(*measure, &shared.known)?;
                Found::Menu { workspaces, sum: grouping.whole().sum() }
            }
            Question::Streak => match &self.beside.reports {
                Some(reports) => Found::Streak { days: Some(streak(&self.figures.rows, reports, self.now, self.zone)?) },
                None => Found::Streak { days: None },
            },
            Question::Awards => Found::Awards { awards: self.beside.awards.clone() },
        };
        let week = match self.period {
            Some(Period::Week { of }) => Some(self.week(of)?),
            _ => None,
        };
        Some(Answer {
            question: self.question.clone(),
            first: Date(Day::of(current.from, self.zone)?),
            // A window still to come ends before it begins.
            last: Date(Day::of(current.to.max(current.from), self.zone)?),
            week,
            used: self.rows(current).next().is_some(),
            found,
        })
    }

    fn week(&self, of: Option<Date>) -> Option<WeekAsked> {
        let week = week(of, self.now, self.zone)?;
        let older = self.figures.rows.first().is_some_and(|row| row.at < self.spans.current.from);
        let before = if older { Some(Date(week.before()?)) } else { None };
        Some(WeekAsked { monday: Date(week.monday), over: week.over, before, after: week.after.map(Date) })
    }
}

/// Whose usage a question is about; everybody's where nothing is said.
#[derive(Clone, Copy, Default)]
struct Whose<'a> {
    scope: Option<&'a Identity>,
    agent: Option<&'a str>,
}

impl<'a> Whose<'a> {
    fn rows(self, rows: &'a [Entry]) -> impl Iterator<Item = &'a Entry> + Clone + use<'a> {
        let is_its = move |row: &&Entry| self.scope.is_none_or(|scope| *row.workspace == *scope) && self.agent.is_none_or(|agent| row.session.agent == agent);
        rows.iter().filter(is_its)
    }
}

#[cfg(test)]
mod tests {
    use super::super::ask::{Group, GroupOf, List, UsedWorkspace};
    use super::super::compare::Comparison;
    use super::super::state::fixtures::{self, figures};
    use super::super::sums::fixtures::{agent, entry, in_pane, model, tokens, unpriced, workspace};
    use super::super::sums::Measure;
    use super::super::teams::{Provenance, Team, TeamKey};
    use super::*;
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

    fn of(id: &str) -> Option<Identity> {
        Some(Identity::Token { id: id.into() })
    }

    fn totals(span: Period, scope: Option<Identity>) -> Question {
        Question::Totals { span, scope, measure: Measure::Tokens, compare: true }
    }

    fn days(span: Period, scope: Option<Identity>) -> Question {
        Question::Timeline { step: Step::Day, span, scope, measure: Measure::Tokens }
    }

    /// Every group, set against the time before.
    fn groups(by: By, span: Period, scope: Option<Identity>) -> Question {
        Question::Groups { by, within: None, span, scope, measure: Measure::Tokens, list: List::Every, compare: true }
    }

    fn sessions_within(key: GroupKey, span: Period) -> Question {
        Question::Groups { by: By::Session, within: Some(key), span, scope: None, measure: Measure::Tokens, list: List::Every, compare: false }
    }

    fn listed(figures: &Figures, question: Question) -> Vec<Group> {
        match asked(figures, question).found {
            Found::Groups { groups, rest: None, .. } => groups,
            other => panic!("{other:?}"),
        }
    }

    fn asked(figures: &Figures, question: Question) -> Answer {
        answer(figures, &[question], &Beside::default(), now(), &utc()).unwrap().answers.remove(0)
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
        let reply = answer(&figures, &questions, &Beside { rev: 7, ..Beside::default() }, now(), &utc()).unwrap();
        assert_eq!((reply.rev, reply.now, reply.held_back, reply.ledger_since), (7, now(), 2, Some(date(10))));
        assert_eq!(reply.holds_until, at(22, 15, 0), "the earliest of all of them");
        assert_eq!(reply.answers.iter().map(|answer| answer.question.clone()).collect::<Vec<_>>(), questions);
        assert_eq!(reply.answers.iter().map(|answer| (answer.first, answer.last)).collect::<Vec<_>>(), [(date(16), date(22)), (date(22), date(22))]);
        let Found::Totals { sum, .. } = &reply.answers[0].found else { panic!() };
        assert_eq!(sum.tokens, 6.0);
        assert_eq!(answer(&figures, &[], &Beside::default(), now(), &utc()), None);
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
        assert!(asked(&fixtures::figures(vec![used(now(), 0.0)]), totals(Period::Today, None)).used, "a row that counted nothing is some");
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
    fn a_week_says_which_it_is_and_which_are_beside_it() {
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
        let after = |of| asked(&figures(Vec::new()), totals(Period::Week { of }, None)).week.unwrap().after;
        assert_eq!([None, Some(date(14)), Some(date(7))].map(after), [None, None, Some(date(14))], "the one that goes on is asked for by no day");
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

    /// The first three groups of this week, and what the rest is.
    fn first_three(by: By) -> Question {
        Question::Groups { by, within: None, span: this_week(), scope: None, measure: Measure::Tokens, list: List::Top { n: 3 }, compare: false }
    }

    #[test]
    fn all_that_is_asked_of_a_week_adds_up_to_the_same() {
        let row = |day, on: &str, team, count| {
            let row = used(at(day, 9, 0), count);
            in_pane("", team, Entry { model: Some(model("p", on, None)), ..row })
        };
        let figures = figures(vec![
            row(20, "a", Team::None, 100.0),
            row(21, "a", recorded("a", "A"), 16.0),
            row(21, "b", recorded("b", "B"), 8.0),
            row(22, "c", recorded("c", "C"), 4.0),
            row(22, "d", Team::None, 2.0),
            row(22, "e", Team::Unknown, 1.0),
        ]);
        let questions = [
            totals(this_week(), None),
            first_three(By::Model),
            first_three(By::Team),
            Question::Rhythm { span: this_week(), measure: Measure::Tokens },
            days(Period::Weeks { count: 18 }, None),
        ];
        let reply = answer(&figures, &questions, &Beside::default(), now(), &utc()).unwrap();
        let tokens = |answer: &Answer| match &answer.found {
            Found::Totals { sum, .. } => sum.tokens,
            Found::Groups { groups, rest, .. } => {
                let rest = rest.as_ref().expect("two are not shown");
                assert_eq!((groups.len(), rest.groups, rest.sum.tokens), (3, 2, 3.0));
                groups.iter().map(|group| group.sum.tokens).sum::<f64>() + rest.sum.tokens
            }
            Found::Rhythm(rhythm) => {
                let hours: f64 = rhythm.hours.iter().map(|sum| sum.tokens).sum();
                assert_eq!(hours, 31.0);
                rhythm.weekdays.iter().map(|sum| sum.tokens).sum()
            }
            Found::Timeline { steps } => steps.iter().filter(|step| step.day >= date(21)).map(|step| step.sum.tokens).sum(),
            other => panic!("{other:?}"),
        };
        assert_eq!(reply.answers.iter().map(tokens).collect::<Vec<_>>(), [31.0; 5]);
    }

    #[test]
    fn a_grouping_by_team_says_that_one_is_inferred_also_when_it_is_not_shown() {
        let row = |team, count| in_pane("", team, used(at(21, 9, 0), count));
        let inferred = |last: Team, question| {
            let rows = vec![row(recorded("a", "A"), 9.0), row(recorded("b", "B"), 8.0), row(recorded("c", "C"), 7.0), row(Team::None, 2.0), row(last, 1.0)];
            match asked(&figures(rows), question).found {
                Found::Groups { groups, some_inferred, .. } => (groups.len(), some_inferred),
                other => panic!("{other:?}"),
            }
        };
        assert_eq!(inferred(filled("D"), first_three(By::Team)), (3, true));
        assert_eq!(inferred(filled("A"), first_three(By::Team)), (4, true), "it joined the recorded one");
        assert_eq!(inferred(Team::Unknown, first_three(By::Team)), (3, false));
        assert_eq!(inferred(filled("D"), first_three(By::Agent)), (1, false), "nothing is said of teams there");
    }

    #[test]
    fn weeks_of_days_have_each_day_once_also_where_the_clock_changes() {
        let berlin = Zone::named("Europe/Berlin").unwrap();
        for (today, changed, first, count) in [((2026, 12, 22), (2026, 10, 25), (2026, 8, 24), 121), ((2027, 4, 4), (2027, 3, 28), (2026, 11, 30), 126)] {
            let day = |(year, month, day)| Day::new(year, month, day).unwrap();
            let local = |day: Day, hour| day.at(Clock::new(hour, 30).unwrap(), &berlin).unwrap();
            let rows = vec![used(local(day(changed), 0), 1.0), used(local(day(changed), 23), 2.0)];
            let question = days(Period::Weeks { count: 18 }, None);
            let answer = answer(&figures(rows), &[question], &Beside::default(), local(day(today), 12), &berlin).unwrap().answers.remove(0);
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
        let groups = listed(&figures, groups(By::Workspace, Period::Last { days: 3 }, None));
        let told = |group: &Group| match &group.of {
            GroupOf::Workspace(of) => (of.name.clone(), of.folder.clone(), of.first, of.last, group.sum.tokens),
            other => panic!("{other:?}"),
        };
        let a = ("ws-a by name".to_string(), "/r".to_string(), date(3), date(21), 1.0);
        let b = ("ws-b by name".to_string(), "/r".to_string(), date(22), date(22), 3.0);
        assert_eq!(groups.iter().map(told).collect::<Vec<_>>(), [b, a]);
    }

    /// Whose each group is, how it is known, and its tokens.
    fn teams(figures: &Figures, span: Period) -> Vec<(TeamKey, Option<String>, Provenance, f64)> {
        let told = |group: Group| match group.of {
            GroupOf::Team { team, name, provenance, .. } => (team, name, provenance, group.sum.tokens),
            other => panic!("not a team: {other:?}"),
        };
        listed(figures, groups(By::Team, span, None)).into_iter().map(told).collect()
    }

    fn recorded(id: &str, name: &str) -> Team {
        Team::Recorded { id: id.into(), name: name.into() }
    }

    fn filled(name: &str) -> Team {
        Team::Filled { name: name.into() }
    }

    #[test]
    fn a_team_is_the_same_for_every_period_and_says_how_it_is_known() {
        let of = |team, row| in_pane("", team, row);
        let figures = figures(vec![
            // Renamed within the week, and filled in for older usage.
            of(filled("New"), used(at(1, 9, 0), 100.0)),
            of(recorded("a", "Old"), used(at(20, 9, 0), 40.0)),
            of(filled("New"), used(at(21, 9, 0), 5.0)),
            of(recorded("a", "New"), used(at(5, 9, 0), 0.0)),
            of(recorded("a", "New"), used(at(22, 9, 0), 5.0)),
            // Two that have one name, and a row that has no more than that.
            of(recorded("b", "Twin"), used(at(20, 9, 0), 30.0)),
            of(recorded("c", "Twin"), used(at(20, 9, 0), 20.0)),
            of(filled("Twin"), used(at(20, 9, 0), 10.0)),
            of(Team::None, used(at(20, 9, 0), 3.0)),
            of(Team::Unknown, used(at(20, 9, 0), 2.0)),
        ]);
        let id = |id: &str| TeamKey::Recorded { id: id.into() };
        let name = |name: &str| Some(name.to_string());
        let told = |new| {
            vec![
                (id("a"), name("New"), Provenance::Mixed, new),
                (id("b"), name("Twin"), Provenance::Recorded, 30.0),
                (id("c"), name("Twin"), Provenance::Recorded, 20.0),
                (TeamKey::Filled { name: "Twin".into() }, name("Twin"), Provenance::Inferred, 10.0),
                (TeamKey::None, None, Provenance::Recorded, 3.0),
                (TeamKey::Unknown, None, Provenance::Recorded, 2.0),
            ]
        };
        assert_eq!(teams(&figures, WEEK), told(50.0));
        assert_eq!(teams(&figures, Period::All), told(150.0));
        // Today it is recorded alone, and still the same team.
        assert_eq!(teams(&figures, Period::Today), [(id("a"), name("New"), Provenance::Recorded, 5.0)]);
    }

    #[test]
    fn a_team_carries_its_workspace_and_the_days_it_was_ever_used() {
        let row = |team, at| in_pane("", team, workspace("ws-b", used(at, 1.0)));
        let core = |at| row(recorded("a", "Core"), at);
        let figures = figures(vec![row(Team::None, at(1, 9, 0)), core(at(3, 9, 0)), core(at(20, 9, 0))]);
        match &listed(&figures, groups(By::Team, WEEK, None))[..] {
            [Group { of: GroupOf::Team { workspace, first, last, .. }, .. }] => {
                let whole = UsedWorkspace { identity: of("ws-b").unwrap(), name: "ws-b by name".into(), folder: "/r".into(), first: date(1), last: date(20) };
                assert_eq!((workspace, *first, *last), (&whole, date(3), date(20)));
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_session_is_called_by_its_panes_last_name_for_every_period() {
        let row = |day, name: &str| in_pane(name, Team::Unknown, used(at(day, 9, 0), 1.0));
        let figures = figures(vec![row(1, "Fix the feed"), row(21, ""), workspace("ws-b", row(22, ""))]);
        for span in [Period::Today, WEEK, Period::All] {
            let told = listed(&figures, groups(By::Session, span, None)).remove(0).of;
            let session = GroupOf::Session {
                agent: "claude".into(),
                id: "s".into(),
                workspace: of("ws-b").unwrap(),
                workspace_name: "ws-b by name".into(),
                name: Some("Fix the feed".into()),
            };
            assert_eq!(told, session, "{span:?}");
        }
    }

    #[test]
    fn an_opened_group_has_its_sessions_and_their_shares_are_of_it() {
        let row = |session: &str, count| entry(at(21, 9, 0), session, tokens(count, 0.0, 0.0, 0.0));
        let in_team = |team, row| in_pane("", team, row);
        let figures = figures(vec![
            in_team(recorded("a", "Core"), row("one", 3.0)),
            in_team(filled("Core"), row("two", 1.0)),
            in_team(Team::None, agent("codex", row("three", 12.0))),
            workspace("ws-b", in_team(recorded("a", "Core"), Entry { model: None, ..row("four", 8.0) })),
        ]);
        let within = |key| {
            let of = |group: Group| match group.of {
                GroupOf::Session { id, .. } => (id, group.share),
                other => panic!("not a session: {other:?}"),
            };
            listed(&figures, sessions_within(key, WEEK)).into_iter().map(of).collect::<Vec<_>>()
        };
        let told = |sessions: &[(&str, f64)]| sessions.iter().map(|(id, share)| (id.to_string(), Some(*share))).collect::<Vec<_>>();
        let core = GroupKey::Team { workspace: of("ws-a").unwrap(), team: TeamKey::Recorded { id: "a".into() } };
        assert_eq!(within(core), told(&[("one", 0.75), ("two", 0.25)]), "with what was filled in, and nothing of another workspace");
        assert_eq!(within(GroupKey::Team { workspace: of("ws-a").unwrap(), team: TeamKey::None }), told(&[("three", 1.0)]));
        assert_eq!(within(GroupKey::Workspace { identity: of("ws-b").unwrap() }), told(&[("four", 1.0)]));
        assert_eq!(within(GroupKey::Agent { agent: "codex".into() }), told(&[("three", 1.0)]));
        assert_eq!(within(GroupKey::UnknownModel), told(&[("four", 1.0)]));
        let opus = (*model("anthropic", "opus", None).key).clone();
        assert_eq!(within(GroupKey::Model { identity: opus }), told(&[("three", 0.75), ("one", 0.1875), ("two", 0.0625)]));
        assert_eq!(within(GroupKey::Agent { agent: "nobody".into() }), []);
    }

    /// Asked for together, they are of one state: what a group used is what
    /// its sessions used.
    #[test]
    fn a_group_and_its_sessions_add_up_to_the_same() {
        let figures = figures(vec![used(at(20, 9, 0), 1.5), agent("codex", used(at(21, 9, 0), 4.0)), used(at(22, 9, 0), 2.0)]);
        let questions = [groups(By::Agent, WEEK, None), sessions_within(GroupKey::Agent { agent: "claude".into() }, WEEK)];
        let reply = answer(&figures, &questions, &Beside::default(), now(), &utc()).unwrap();
        let sums = |at: usize| match &reply.answers[at].found {
            Found::Groups { groups, .. } => groups.iter().map(|group| group.sum.tokens).collect::<Vec<_>>(),
            other => panic!("{other:?}"),
        };
        assert_eq!((sums(0), sums(1)), (vec![4.0, 3.5], vec![3.5]));
    }

    fn compared(figures: &Figures, question: Question) -> (bool, Vec<Option<Comparison>>) {
        match asked(figures, question).found {
            Found::Groups { groups, comparable, .. } => (comparable, groups.into_iter().map(|group| group.comparison).collect()),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn each_group_is_compared_with_the_same_one_before() {
        let of = |id: &str, at, count| agent(id, used(at, count));
        let rows = |began| vec![of("gone", began, 9.0), of("grows", at(10, 9, 0), 2.0), of("grows", at(20, 9, 0), 6.0), of("new", at(21, 9, 0), 1.0)];
        let old = figures(rows(at(9, 0, 0)));
        assert_eq!(compared(&old, groups(By::Agent, WEEK, None)), (true, vec![Some(Comparison::Changed { by: 2.0 }), Some(Comparison::NothingBefore)]));
        assert_eq!(compared(&old, sessions_within(GroupKey::Agent { agent: "grows".into() }, WEEK)), (true, vec![None]), "nobody asked");
        // The ledger's beginning counts, though "grows" was used since.
        let young = figures(rows(at(9, 0, 1)));
        assert_eq!(compared(&young, groups(By::Agent, WEEK, None)), (false, vec![Some(Comparison::LedgerTooYoung); 2]));
        assert!(!compared(&old, groups(By::Agent, Period::Last { days: 90 }, None)).0);
        let (comparable, all) = compared(&old, groups(By::Agent, Period::All, None));
        assert_eq!((comparable, all), (false, vec![Some(Comparison::NoPriorPeriod); 3]));
    }

    #[test]
    fn a_group_says_whose_it_is_and_when_it_was_used_last() {
        let figures = figures(vec![used(at(20, 9, 0), 1.0), agent("codex", used(at(21, 9, 30), 3.0)), used(at(1, 9, 0), 50.0)]);
        let model = listed(&figures, groups(By::Model, WEEK, None)).remove(0);
        let amounts: Vec<_> = model.agents.iter().map(|of| (of.agent.as_str(), of.amount)).collect();
        assert_eq!((amounts, model.last_at), (vec![("claude", Some(1.0)), ("codex", Some(3.0))], at(21, 9, 30)));
    }

    #[test]
    fn models_say_since_when_they_are_booked_if_some_usage_there_is_older() {
        let rows = vec![workspace("ws-b", used(at(1, 9, 0), 1.0)), used(at(17, 9, 0), 1.0), used(now(), 1.0)];
        let figures = Figures { per_model_since: Some(at(17, 8, 0)), ..figures(rows) };
        let since = |by, span, scope| match asked(&figures, groups(by, span, scope)).found {
            Found::Groups { per_model_since, .. } => per_model_since,
            other => panic!("{other:?}"),
        };
        assert_eq!(since(By::Model, Period::All, None), Some(date(17)));
        assert_eq!(since(By::Model, Period::All, of("ws-a")), None, "nothing of it is older");
        assert_eq!(since(By::Model, WEEK, None), None, "the week begins earlier, but nothing was used then");
        assert_eq!(since(By::Agent, Period::All, None), None);
        assert_eq!(since(By::Model, Period::All, of("ws-c")), None);
    }

    #[test]
    fn every_group_is_listed_however_many_there_are() {
        let rows = (0..300).map(|number| entry(at(21, 9, 0), &format!("s{number}"), tokens(1.0, 0.0, 0.0, 0.0)));
        assert_eq!(listed(&figures(rows.collect()), groups(By::Session, WEEK, None)).len(), 300);
    }

    /// Monday cost more, and Tuesday did more.
    #[test]
    fn every_answer_is_in_the_measure_asked_for() {
        let monday = entry(at(21, 9, 0), "s", tokens(1_000.0, 0.0, 0.0, 5_000.0));
        let figures = figures(vec![used(at(7, 9, 0), 1.0), used(at(14, 9, 0), 1_000.0), monday, agent("codex", used(at(22, 9, 0), 2_000.0))]);
        for (measure, change, amount, first, busiest) in [(Measure::Spend, 7.0, 6.0, "claude", 21), (Measure::Tokens, 2.0, 1_000.0, "codex", 22)] {
            let (span, scope) = (this_week(), None);
            let questions = [
                Question::Totals { span, scope: scope.clone(), measure, compare: true },
                Question::Timeline { step: Step::Day, span, scope: scope.clone(), measure },
                Question::Groups { by: By::Agent, within: None, span, scope, measure, list: List::Every, compare: false },
                Question::Rhythm { span, measure },
            ];
            let found: Vec<Found> = answer(&figures, &questions, &Beside::default(), now(), &utc()).unwrap().answers.into_iter().map(|answer| answer.found).collect();
            let [Found::Totals { comparison, .. }, Found::Timeline { steps }, Found::Groups { groups, .. }, Found::Rhythm(rhythm)] = &found[..] else { panic!("{found:?}") };
            assert_eq!(*comparison, Some(Comparison::Changed { by: change }));
            assert_eq!(steps[0].agents[0].amount, Some(amount));
            assert_eq!(groups[0].of, GroupOf::Agent { agent: first.into() });
            assert_eq!(rhythm.busiest.as_ref().map(|busiest| busiest.day), Some(date(busiest)));
        }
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
        let questions = [
            groups(By::Agent, WEEK, None),
            groups(By::Session, WEEK, None),
            sessions_within(GroupKey::Agent { agent: "codex".into() }, WEEK),
            sessions_within(GroupKey::Agent { agent: "claude".into() }, WEEK),
            groups(By::Team, WEEK, None),
            groups(By::Agent, WEEK, of("ws-a")),
            groups(By::Agent, Period::Today, None),
            groups(By::Workspace, WEEK, None),
            Question::Menu { span: Period::Today, measure: Measure::Tokens },
            Question::Menu { span: WEEK, measure: Measure::Spend },
        ];
        let together = answer(&figures, &questions, &Beside::default(), now(), &utc()).unwrap().answers;
        let alone: Vec<Answer> = questions.iter().map(|question| asked(&figures, question.clone())).collect();
        assert_eq!(together, alone);
    }

    #[test]
    fn an_answer_holds_as_long_as_what_it_tells() {
        let until = |rows: Vec<Entry>, question| answer(&figures(rows), &[question], &Beside::default(), now(), &utc()).unwrap().holds_until;
        // Yesterday at 14:55 comes into what today is compared with.
        let rows = || vec![used(at(1, 0, 0), 1.0), workspace("ws-b", used(at(21, 14, 55), 1.0)), used(now(), 1.0)];
        assert_eq!(until(rows(), totals(Period::Today, None)), at(22, 14, 55));
        assert_eq!(until(rows(), totals(Period::Today, of("ws-a"))), at(22, 15, 0), "it is another workspace's");
        assert_eq!(until(rows(), days(Period::Today, None)), at(22, 15, 0), "it compares nothing");
        assert_eq!(until(rows(), groups(By::Agent, Period::Today, None)), at(22, 14, 55), "so are groups compared");
        assert_eq!(until(rows(), sessions_within(GroupKey::UnknownModel, Period::Today)), at(22, 15, 0));
        assert_eq!(until(rows(), days(WEEK, None)), at(23, 0, 0));
        let hours = Question::Timeline { step: Step::Hour, span: WEEK, scope: None, measure: Measure::Tokens };
        assert_eq!(until(rows(), hours), at(22, 15, 0), "its last hour is not over");
        let ahead = [rows(), vec![used(now() + 2 * MINUTE, 1.0)]].concat();
        assert_eq!(until(ahead, days(WEEK, None)), now() + 2 * MINUTE, "a clock ahead of ours");
    }

    #[test]
    fn a_ledger_with_nothing_in_it_answers_too() {
        let empty = figures(Vec::new());
        let reply = answer(&empty, &[totals(WEEK, None), days(Period::All, None)], &Beside::default(), now(), &utc()).unwrap();
        assert_eq!((reply.ledger_since, reply.answers.iter().any(|answer| answer.used)), (None, false));
        assert_eq!(comparison(reply.answers[0].clone()), Comparison::NoUsage);
    }
}
