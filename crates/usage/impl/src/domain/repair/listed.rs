//! The double counts as the user is shown them: figures and codes.

use std::collections::BTreeMap;

use serde::Serialize;
use ts_rs::TS;

use super::decided::{Correction, Decision};
use super::{Checked, Line, Run, Why};
use crate::domain::ledger::{Contents, Session};
use crate::domain::model::{Place, TokenCounts};
use crate::domain::models;
use crate::domain::pricing::Usage;

#[derive(Clone, Debug, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "usage/", rename = "UsageRepairs")]
pub struct Listed {
    /// Not every session was looked through yet, or not since a line in it was
    /// decided.
    pub checking: bool,
    /// Not decided.
    pub offered: Vec<Row>,
    /// The latest one first.
    pub decided: Vec<DecidedRow>,
    /// The sessions with figures nobody can account for that are not offered.
    pub unchecked: Vec<Unchecked>,
}

#[derive(Clone, Debug, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "usage/", rename = "UsageRepairRow")]
pub struct Row {
    pub session: Session,
    pub model: String,
    /// What the figures call it; none when nobody said on which it was.
    pub model_name: Option<String>,
    #[ts(type = "number")]
    pub quarter: i64,
    /// When the quarter hour begins and when it is over, unix ms.
    pub start: f64,
    pub end: f64,
    /// What was counted twice.
    pub tokens: TokenCounts,
    /// What it cost, at the price it was booked with; none where that is not
    /// known.
    pub cost_usd: Option<f64>,
    /// The calls that were counted twice.
    pub run: Run,
    /// What its bucket holds now, and where it was spent; none where that is
    /// gone.
    pub booked: Option<TokenCounts>,
    pub place: Option<Place>,
}

#[derive(Clone, Debug, PartialEq, Serialize, TS)]
#[ts(export, export_to = "usage/", rename = "UsageRepairDecided")]
pub struct DecidedRow {
    #[ts(type = "number")]
    pub id: i64,
    pub decision: Decision,
    pub row: Row,
}

#[derive(Clone, Debug, PartialEq, Serialize, TS)]
#[ts(export, export_to = "usage/", rename = "UsageRepairUnchecked")]
pub struct Unchecked {
    pub session: Session,
    /// Each reason once.
    pub why: Vec<Why>,
}

/// `checked` is what is known of each session named for it; nothing of one
/// that was not looked through.
pub fn listed(contents: &Contents, checked: Option<&BTreeMap<Session, Option<&Checked>>>) -> Listed {
    let known = || checked.into_iter().flatten().filter_map(|(session, checked)| Some((session, (*checked)?)));
    let decided = contents.corrections.iter().rev();
    let unchecked = known().filter(|(_, checked)| !checked.refused.is_empty()).map(|(session, checked)| {
        let mut why: Vec<Why> = checked.refused.iter().map(|refused| refused.why).collect();
        why.sort();
        why.dedup();
        Unchecked { session: session.clone(), why }
    });
    Listed {
        checking: checked.is_none_or(|checked| checked.values().any(Option::is_none)),
        offered: known().flat_map(|(session, checked)| checked.lines.iter().map(move |line| row(contents, session, line))).collect(),
        decided: decided.map(|(id, Correction { session, line, decision })| DecidedRow { id: *id, decision: *decision, row: row(contents, session, line) }).collect(),
        unchecked: unchecked.collect(),
    }
}

fn row(contents: &Contents, session: &Session, line: &Line) -> Row {
    let slot = line.slot();
    let bucket = contents.sessions.get(session).and_then(|spent| spent.buckets.get(&slot));
    let priced = contents.journal.price(Usage { model: &slot.model, mode: &slot.mode, tier: slot.tier, at: slot.start(), tokens: &line.tokens });
    let known = models::key(&slot.model, slot.start(), &contents.journal);
    Row {
        session: session.clone(),
        model: line.model.clone(),
        model_name: known.map(|_| models::name(&slot.model, priced.name, &contents.journal).text),
        quarter: line.quarter,
        start: slot.start(),
        end: slot.end(),
        tokens: line.tokens.clone(),
        cost_usd: priced.cost_usd,
        run: line.run,
        booked: bucket.map(|bucket| bucket.tokens.clone()),
        place: bucket.map(|bucket| bucket.place.clone()),
    }
}
