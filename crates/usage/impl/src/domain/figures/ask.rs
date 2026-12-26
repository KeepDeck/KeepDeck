//! What a reader of the figures asks, and what is answered: dates of the
//! reader's calendar, never instants to be cut into days, and codes, never
//! sentences.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::compare::Comparison;
use super::spans::{Date, Period};
use super::sums::{Measure, Sum, Tally};
use super::teams::{Provenance, TeamKey};
use crate::domain::awards::standing::Awards;
use crate::domain::models;
use crate::domain::places::Identity;

/// `scope` is the workspace whose usage alone counts; none for all of them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "usage/", rename = "UsageQuestion")]
pub enum Question {
    /// What it adds up to; with `compare` also against the time before.
    Totals { span: Period, scope: Option<Identity>, measure: Measure, compare: bool },
    /// By what it was spent on or by whom, the largest first; with `within`
    /// only of what one group used, and with `compare` each against the same
    /// one in the time before.
    Groups { by: By, within: Option<GroupKey>, span: Period, scope: Option<Identity>, measure: Measure, list: List, compare: bool },
    /// Step by step, a quiet one too.
    Timeline { step: Step, span: Period, scope: Option<Identity>, measure: Measure },
    /// By weekday and by hour of the day, and the day with the most.
    Rhythm { span: Period, measure: Measure },
    /// What an agent used inside the window of one of its limits.
    Window(Window),
    /// Every workspace to choose from.
    Menu { span: Period, measure: Measure },
    /// On how many days in a row, up to now, an agent was used.
    Streak,
    /// What was won, and how far it is to what can be.
    Awards,
}

/// A stretch of time that is no period of the calendar, both ends in it, unix
/// ms; what is still to come of it is not told.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "usage/", rename = "UsageWindow")]
pub struct Window {
    pub agent: String,
    #[ts(type = "number")]
    pub from: i64,
    #[ts(type = "number")]
    pub to: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "usage/", rename = "UsageGrouping")]
pub enum By {
    Workspace,
    Team,
    Agent,
    Model,
    Session,
}

/// One group among those of its kind, a session aside: what it used is asked
/// for by it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "usage/", rename = "UsageGroupKey")]
pub enum GroupKey {
    Workspace { identity: Identity },
    Team { workspace: Identity, team: TeamKey },
    Agent { agent: String },
    Model { identity: models::Key },
    UnknownModel,
}

/// Which of the groups are wanted. The rest is told as one, and only when it
/// is two or more: a line that says "1 more" takes the place of the one it
/// hides.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "usage/", rename = "UsageList")]
pub enum List {
    Every,
    /// The first `n`, and the rest.
    Top { n: u16 },
    /// All of them, and beside them the rest after the first `n`.
    EveryAndTop { n: u16 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "usage/", rename = "UsageStepLength")]
pub enum Step {
    Hour,
    Day,
}

/// The answers to questions asked together: all from one state of the
/// ledger, at one moment and in one zone.
#[derive(Clone, Debug, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "usage/", rename = "UsageReply")]
pub struct Reply {
    /// The state of the ledger, a later one with a higher number.
    #[ts(type = "number")]
    pub rev: u64,
    /// The moment it was asked at, unix ms.
    #[ts(type = "number")]
    pub now: i64,
    /// Until when all of it holds if nothing is booked, later than `now`.
    #[ts(type = "number")]
    pub holds_until: i64,
    /// Of the ledger's first row; none when it is empty.
    pub ledger_since: Option<Date>,
    /// Entries set aside, which no figure holds.
    #[ts(type = "number")]
    pub held_back: u64,
    /// In the order of the questions.
    pub answers: Vec<Answer>,
}

#[derive(Clone, Debug, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "usage/", rename = "UsageAnswer")]
pub struct Answer {
    pub question: Question,
    /// The first and the last day asked for.
    pub first: Date,
    pub last: Date,
    /// When a week was asked for.
    pub week: Option<WeekAsked>,
    /// Whether there was any usage then, in the workspace asked for: one that
    /// counted no tokens is some.
    pub used: bool,
    pub found: Found,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "usage/", rename = "UsageWeek")]
pub struct WeekAsked {
    pub monday: Date,
    /// All of it is told, not only what there is so far.
    pub over: bool,
    /// The Monday of the week before; none when nothing in the ledger is
    /// older than this one.
    pub before: Option<Date>,
    /// The Monday of the week after; none when that is the one that goes on,
    /// and none for that one.
    pub after: Option<Date>,
}

#[derive(Clone, Debug, PartialEq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[ts(export, export_to = "usage/", rename = "UsageFound")]
pub enum Found {
    Totals {
        sum: Sum,
        comparison: Option<Comparison>,
        /// The same of all of it, the cache reads too: in money they are one.
        comparison_of_all: Option<Comparison>,
    },
    Groups {
        groups: Vec<Group>,
        rest: Option<Rest>,
        /// Whether the ledger holds a time before this one to compare with.
        /// A single group may have nothing to be compared with even so.
        comparable: bool,
    },
    Timeline { steps: Vec<StepSum> },
    Rhythm(Rhythm),
    /// Days of a window of two days or more, else hours. None are told while
    /// it has not begun.
    Window { step: Step, steps: Vec<WindowStep> },
    /// `sum` is that of all of them together.
    Menu { workspaces: Vec<MenuLine>, sum: Sum },
    /// None while the file of the days with a report is not read.
    Streak { days: Option<u32> },
    /// None while the file of the awards is not read, or nothing was measured
    /// yet. They are those of the last measuring, up to some seconds older
    /// than the other answers of the reply.
    Awards { awards: Option<Awards> },
}

#[derive(Clone, Debug, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "usage/", rename = "UsageGroup")]
pub struct Group {
    pub of: GroupOf,
    pub sum: Sum,
    /// Of the amount of all that was asked for, 0 to 1; none when that is
    /// nothing, or when in money none of the group has a known price.
    pub share: Option<f64>,
    /// When it was asked for.
    pub comparison: Option<Comparison>,
    /// Whose it is, by agent id.
    pub agents: Vec<AgentAmount>,
    /// When it was used last in the time asked for, unix ms: how long ago
    /// that is changes by the minute, and is not told here.
    #[ts(type = "number")]
    pub last_at: i64,
}

#[derive(Clone, Debug, PartialEq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[ts(export, export_to = "usage/", rename = "UsageGroupOf")]
pub enum GroupOf {
    Workspace(UsedWorkspace),
    /// `name` is none for no team and for an unknown one; `first` and `last`
    /// are the days it was used on, ever.
    Team { workspace: UsedWorkspace, team: TeamKey, name: Option<String>, first: Date, last: Date, provenance: Provenance },
    Agent { agent: String },
    /// `identity` is the same however it was booked, `name` is ready to be
    /// shown, and the agent is the one that ran it last.
    Model { identity: models::Key, name: String, agent: String },
    /// Nobody said on which model.
    UnknownModel { agent: String },
    /// The workspace is the one it was in last, `name` the last its pane had.
    Session { agent: String, id: String, workspace: Identity, workspace_name: String, name: Option<String> },
}

/// A workspace as the ledger knows it.
#[derive(Clone, Debug, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "usage/")]
pub struct UsedWorkspace {
    pub identity: Identity,
    /// Name and folder it had last.
    pub name: String,
    pub folder: String,
    /// The first and the last day it was used on, ever.
    pub first: Date,
    pub last: Date,
}

/// The groups after the first ones, as one.
#[derive(Clone, Debug, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "usage/", rename = "UsageRest")]
pub struct Rest {
    /// How many they are, two at least.
    pub groups: u32,
    pub sum: Sum,
    pub share: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "usage/", rename = "UsageStep")]
pub struct StepSum {
    pub day: Date,
    /// None for a whole day.
    pub hour: Option<StepHour>,
    pub sum: Sum,
    /// The agents used in it, by id.
    pub agents: Vec<AgentAmount>,
}

/// It says nothing of money: what was used before the window is taken off the
/// first one, and nobody knows at which price that was booked.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "usage/", rename = "UsageWindowStep")]
pub struct WindowStep {
    /// When it begins and when the next one does, unix ms, neither of them
    /// outside the window.
    #[ts(type = "number")]
    pub from: i64,
    #[ts(type = "number")]
    pub to: i64,
    /// Input, output and cache writes.
    pub tokens: f64,
    pub cache_reads: f64,
}

/// An hour as the reader's clock shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "usage/", rename = "UsageHour")]
pub struct StepHour {
    /// 0 to 23.
    pub hour: i8,
    /// The clock was set back and shows it for the second time.
    pub again: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "usage/", rename = "UsageAgentAmount")]
pub struct AgentAmount {
    pub agent: String,
    /// None in money when none of it has a known price.
    pub amount: Option<f64>,
}

impl AgentAmount {
    pub fn each(tallies: &BTreeMap<&str, Tally<'_>>, measure: Measure) -> Vec<AgentAmount> {
        tallies.iter().map(|(agent, tally)| AgentAmount { agent: (*agent).into(), amount: tally.amount(measure) }).collect()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "usage/", rename = "UsageRhythm")]
pub struct Rhythm {
    /// Seven, from Monday. One still to come is there and holds nothing.
    pub weekdays: Vec<Sum>,
    /// Twenty-four, as the clock shows them: one shown twice is one.
    pub hours: Vec<Sum>,
    /// None when no day has an amount.
    pub busiest: Option<BusiestDay>,
}

#[derive(Clone, Debug, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "usage/", rename = "UsageBusiestDay")]
pub struct BusiestDay {
    pub day: Date,
    pub sum: Sum,
}

#[derive(Clone, Debug, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "usage/", rename = "UsageMenuLine")]
pub struct MenuLine {
    pub workspace: UsedWorkspace,
    pub sum: Sum,
    pub share: Option<f64>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use keepdeck_calendar::Day;
    use serde_json::json;

    #[test]
    fn a_question_reads_as_the_page_writes_it() {
        let read = |question| serde_json::from_value::<Question>(question).expect("the wire the page sends");
        let folder = Identity::Number { id: "ws-3".into(), folder: "/r".into() };
        assert_eq!(
            read(json!({ "kind": "totals", "span": { "kind": "today" }, "scope": { "kind": "number", "id": "ws-3", "folder": "/r" }, "measure": "spend", "compare": true })),
            Question::Totals { span: Period::Today, scope: Some(folder), measure: Measure::Spend, compare: true }
        );
        assert_eq!(
            read(json!({ "kind": "groups", "by": "workspace", "within": null, "span": { "kind": "last", "days": 7 }, "scope": null, "measure": "tokens", "list": { "kind": "everyAndTop", "n": 3 }, "compare": true })),
            Question::Groups { by: By::Workspace, within: None, span: Period::Last { days: 7 }, scope: None, measure: Measure::Tokens, list: List::EveryAndTop { n: 3 }, compare: true }
        );
        let workspace = Identity::Token { id: "ws-k3x9".into() };
        for (key, within) in [
            (json!({ "kind": "workspace", "identity": { "kind": "token", "id": "ws-k3x9" } }), GroupKey::Workspace { identity: workspace.clone() }),
            (json!({ "kind": "team", "workspace": { "kind": "token", "id": "ws-k3x9" }, "team": { "kind": "recorded", "id": "team-1" } }), GroupKey::Team { workspace: workspace.clone(), team: TeamKey::Recorded { id: "team-1".into() } }),
            (json!({ "kind": "team", "workspace": { "kind": "token", "id": "ws-k3x9" }, "team": { "kind": "none" } }), GroupKey::Team { workspace, team: TeamKey::None }),
            (json!({ "kind": "agent", "agent": "claude" }), GroupKey::Agent { agent: "claude".into() }),
            (json!({ "kind": "model", "identity": { "provider": null, "id": "Opus" } }), GroupKey::Model { identity: models::Key { provider: None, id: "Opus".into() } }),
            (json!({ "kind": "unknownModel" }), GroupKey::UnknownModel),
        ] {
            let question = json!({ "kind": "groups", "by": "session", "within": key, "span": { "kind": "all" }, "scope": null, "measure": "spend", "list": { "kind": "every" }, "compare": false });
            assert_eq!(read(question), Question::Groups { by: By::Session, within: Some(within), span: Period::All, scope: None, measure: Measure::Spend, list: List::Every, compare: false });
        }
        let monday = Date(Day::new(2026, 12, 21).unwrap());
        for (span, period) in [
            (json!({ "kind": "week", "of": "2026-12-21" }), Period::Week { of: Some(monday) }),
            (json!({ "kind": "week", "of": null }), Period::Week { of: None }),
            (json!({ "kind": "weeks", "count": 18 }), Period::Weeks { count: 18 }),
            (json!({ "kind": "days", "first": "2026-12-21", "last": "2026-12-22" }), Period::Days { first: monday, last: Date(Day::new(2026, 12, 22).unwrap()) }),
        ] {
            assert_eq!(read(json!({ "kind": "menu", "span": span, "measure": "tokens" })), Question::Menu { span: period, measure: Measure::Tokens });
            assert_eq!(serde_json::to_value(period).unwrap(), span, "an answer gives the question back");
        }
        assert_eq!(
            read(json!({ "kind": "window", "agent": "claude", "from": 1_000, "to": 2_000 })),
            Question::Window(Window { agent: "claude".into(), from: 1_000, to: 2_000 })
        );
        for span in [json!({ "kind": "week", "of": "2026-02-30" }), json!({ "kind": "days", "first": "2026-02-28", "last": "2026-02-30" }), json!({ "kind": "days", "first": "2026-02-28" })] {
            assert!(serde_json::from_value::<Question>(json!({ "kind": "menu", "span": span, "measure": "tokens" })).is_err(), "{span}");
        }
        assert_eq!(read(json!({ "kind": "menu", "span": { "kind": "all" }, "measure": "tokens" })), Question::Menu { span: Period::All, measure: Measure::Tokens });
    }

    #[test]
    fn an_answer_tells_dates_and_codes() {
        let day = |day| Date(Day::new(2026, 12, day).unwrap());
        let workspace = UsedWorkspace { identity: Identity::Token { id: "ws-k3x9".into() }, name: "Deck".into(), folder: "/r".into(), first: day(1), last: day(22) };
        assert_eq!(
            serde_json::to_value(GroupOf::Workspace(workspace.clone())).unwrap(),
            json!({ "kind": "workspace", "identity": { "kind": "token", "id": "ws-k3x9" }, "name": "Deck", "folder": "/r", "first": "2026-12-01", "last": "2026-12-22" })
        );
        let identity = models::Key { provider: None, id: "Opus 4.5".into() };
        assert_eq!(
            serde_json::to_value(GroupOf::Model { identity, name: "Opus 4.5".into(), agent: "claude".into() }).unwrap(),
            json!({ "kind": "model", "identity": { "provider": null, "id": "Opus 4.5" }, "name": "Opus 4.5", "agent": "claude" })
        );
        assert_eq!(serde_json::to_value(GroupOf::UnknownModel { agent: "claude".into() }).unwrap(), json!({ "kind": "unknownModel", "agent": "claude" }));
        let team = GroupOf::Team {
            workspace: workspace.clone(),
            team: TeamKey::Filled { name: "Core".into() },
            name: Some("Core".into()),
            first: day(3),
            last: day(20),
            provenance: Provenance::Inferred,
        };
        assert_eq!(
            serde_json::to_value(team).unwrap(),
            json!({
                "kind": "team",
                "workspace": { "identity": { "kind": "token", "id": "ws-k3x9" }, "name": "Deck", "folder": "/r", "first": "2026-12-01", "last": "2026-12-22" },
                "team": { "kind": "filled", "name": "Core" }, "name": "Core", "first": "2026-12-03", "last": "2026-12-20", "provenance": "inferred"
            })
        );
        let session = GroupOf::Session { agent: "claude".into(), id: "s".into(), workspace: workspace.identity, workspace_name: "Deck".into(), name: None };
        assert_eq!(
            serde_json::to_value(session).unwrap(),
            json!({ "kind": "session", "agent": "claude", "id": "s", "workspace": { "kind": "token", "id": "ws-k3x9" }, "workspaceName": "Deck", "name": null })
        );
        let steps = vec![WindowStep { from: 1_000, to: 2_000, tokens: 3.0, cache_reads: 4.0 }];
        assert_eq!(
            serde_json::to_value(Found::Window { step: Step::Day, steps }).unwrap(),
            json!({ "kind": "window", "step": "day", "steps": [{ "from": 1_000, "to": 2_000, "tokens": 3.0, "cacheReads": 4.0 }] })
        );
        assert_eq!(serde_json::to_value(Comparison::LedgerTooYoung).unwrap(), json!({ "kind": "ledgerTooYoung" }));
        let empty = Reply { rev: 1, now: 2, holds_until: 3, ledger_since: None, held_back: 0, answers: Vec::new() };
        assert_eq!(serde_json::to_value(empty).unwrap(), json!({ "rev": 1, "now": 2, "holdsUntil": 3, "ledgerSince": null, "heldBack": 0, "answers": [] }));
    }
}
