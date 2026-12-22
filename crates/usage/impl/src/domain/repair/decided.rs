//! What the user decided of the double counts that were offered, and what a
//! decision changes. A line is taken away, or kept; taken away it can be put
//! back. All three stay known for good, with the amounts: whatever becomes of
//! the proof, they say what was lowered and by how much.
//!
//! NO FIGURE FALLS BELOW NOTHING, and none is put back into a bucket that is
//! gone: then the decision stands as it was.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::{holds, Checked, Left, Line, Why};
use crate::domain::bucket::Slot;
use crate::domain::ledger::{Contents, NoBackup, Session, Trouble};
use crate::domain::model::{TokenCounts, TOKEN_KINDS};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "usage/", rename = "UsageRepairDecision")]
pub enum Decision {
    /// The tokens left their bucket.
    Applied,
    /// They stay, and are not offered again.
    Kept,
    /// They were put back, and are not offered again.
    Undone,
}

/// A line that was decided.
#[derive(Clone, Debug, PartialEq)]
pub struct Correction {
    pub session: Session,
    pub line: Line,
    pub decision: Decision,
}

impl Line {
    /// The bucket it is taken from.
    pub fn slot(&self) -> Slot {
        Slot { quarter: self.quarter, model: self.model.clone(), mode: String::new(), tier: 0 }
    }
}

/// What in this session was decided to stay as it is.
pub fn left(contents: &Contents, session: &Session) -> Vec<Left> {
    let stays = |correction: &&Correction| correction.session == *session && correction.decision != Decision::Applied;
    let left = |Correction { line, .. }: &Correction| Left { model: line.model.clone(), quarter: line.quarter, tokens: line.tokens.clone() };
    contents.corrections.values().filter(stays).map(left).collect()
}

/// A line as it was offered to the user.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "usage/", rename = "UsageRepairOffer")]
pub struct Offer {
    pub session: Session,
    pub model: String,
    #[ts(type = "number")]
    pub quarter: i64,
    pub tokens: TokenCounts,
}

impl Offer {
    fn is(&self, line: &Line) -> bool {
        self.is_at(line) && self.tokens == line.tokens
    }

    fn is_at(&self, line: &Line) -> bool {
        self.model == line.model && self.quarter == line.quarter
    }
}

/// A line the user chose.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "usage/", rename = "UsageRepairPick")]
pub enum Pick {
    Offered(Offer),
    /// One that was decided before, by its number.
    Decided {
        #[ts(type = "number")]
        id: i64,
    },
}

/// Why a line stays as it was.
#[derive(Clone, Debug, PartialEq, Serialize, TS)]
#[serde(tag = "code", rename_all = "camelCase")]
#[ts(export, export_to = "usage/", rename = "UsageRepairNotDone")]
pub enum NotDone {
    /// Its figures are others by now. It is offered with them.
    Changed,
    /// It cannot be proven any more, and is not offered any longer. No reason
    /// where nothing was counted twice there.
    NotProven { why: Option<Why> },
    /// Its bucket no longer holds so much.
    NotHeld,
    /// Its bucket was damaged and set aside: there is nothing to put it back
    /// into.
    NoBucket,
    /// Nothing is known of such a decision.
    Unknown,
}

/// Why nothing at all was done, as far as is known.
#[derive(Clone, Debug, PartialEq)]
pub enum NotNow {
    /// There is no good copy of the store as it was before this build.
    Limited,
    /// None could be made before the change.
    NoCopy(NoBackup),
    Trouble(Trouble),
    /// It was written and nobody heard how that ended, and the store cannot be
    /// looked at now: whether it was done shows once it can.
    Unheard(Trouble),
}

/// What became of the lines the user chose.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outcome {
    /// The numbers of those that are as the user wanted them.
    pub done: Vec<i64>,
    pub not_done: Vec<(Pick, NotDone)>,
    /// The copy of the store as it was before.
    pub copy: Option<String>,
}

/// Decisions as they are written, whole or not at all.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Correcting {
    /// By their numbers. One that was there is replaced.
    pub corrections: BTreeMap<i64, Correction>,
    /// The tokens of each bucket that changes, as they are then. Its counts
    /// stay: no call is gone.
    pub buckets: BTreeMap<(Session, Slot), TokenCounts>,
    /// The models whose running totals' amounts are to be worked out anew:
    /// they came from buckets that held something else.
    pub anew: BTreeSet<(Session, String)>,
}

impl Correcting {
    /// Whether all of it is in the store already.
    pub fn is_in(&self, contents: &Contents) -> bool {
        self.corrections.iter().all(|(id, correction)| contents.corrections.get(id) == Some(correction))
    }
}

/// Decisions on what `contents` hold, one after the other: each finds what the
/// ones before it left.
struct Deciding<'a> {
    contents: &'a Contents,
    correcting: Correcting,
    outcome: Outcome,
}

/// Take the picked lines away. `checked` is what the sessions of the offered
/// ones prove as of now.
pub fn apply(contents: &Contents, picks: &[Pick], checked: &BTreeMap<Session, Checked>) -> (Correcting, Outcome) {
    let mut deciding = Deciding::on(contents);
    let mut proven: BTreeMap<&Session, Vec<&Line>> = checked.iter().map(|(session, checked)| (session, checked.lines.iter().collect())).collect();
    for pick in picks {
        let done = match pick {
            Pick::Decided { id } => deciding.apply_decided(*id),
            Pick::Offered(offer) => {
                let lines = proven.entry(&offer.session).or_default();
                match lines.iter().position(|line| offer.is(line)) {
                    // Chosen twice it is still one.
                    Some(at) => {
                        let line = lines.remove(at).clone();
                        deciding.take_away(deciding.number(), Correction { session: offer.session.clone(), line, decision: Decision::Applied })
                    }
                    None if lines.iter().any(|line| offer.is_at(line)) => Err(NotDone::Changed),
                    None => Err(NotDone::NotProven { why: checked.get(&offer.session).and_then(|checked| why_not(checked, offer)) }),
                }
            }
        };
        deciding.note(pick, done);
    }
    (deciding.correcting, deciding.outcome)
}

/// Why nothing is offered in place of `offer`: the closest reason there is.
fn why_not(checked: &Checked, offer: &Offer) -> Option<Why> {
    let about = |model: Option<&str>, quarter: Option<i64>| {
        let refused = checked.refused.iter().find(|refused| refused.model.as_deref() == model && refused.quarter == quarter);
        refused.map(|refused| refused.why)
    };
    about(Some(&offer.model), Some(offer.quarter)).or_else(|| about(Some(&offer.model), None)).or_else(|| about(None, None))
}

/// Keep the picked lines as they are, of those that are `offered`.
pub fn keep<'a>(contents: &Contents, offers: &[Offer], offered: impl Fn(&Session) -> &'a [Line]) -> (Correcting, Outcome) {
    let mut deciding = Deciding::on(contents);
    for offer in offers {
        // Chosen twice it is still one.
        let is_kept = deciding.correcting.corrections.values().any(|kept| kept.session == offer.session && offer.is(&kept.line));
        let done = match offered(&offer.session).iter().find(|line| offer.is(line)) {
            Some(_) if is_kept => continue,
            Some(line) => {
                let id = deciding.number();
                let kept = Correction { session: offer.session.clone(), line: line.clone(), decision: Decision::Kept };
                deciding.correcting.corrections.insert(id, kept);
                Ok(id)
            }
            None => Err(NotDone::Changed),
        };
        deciding.note(&Pick::Offered(offer.clone()), done);
    }
    (deciding.correcting, deciding.outcome)
}

/// Put back what was taken away with these decisions.
pub fn undo(contents: &Contents, ids: &[i64]) -> (Correcting, Outcome) {
    let mut deciding = Deciding::on(contents);
    for id in ids {
        let done = deciding.put_back(*id);
        deciding.note(&Pick::Decided { id: *id }, done);
    }
    (deciding.correcting, deciding.outcome)
}

impl<'a> Deciding<'a> {
    fn on(contents: &'a Contents) -> Deciding<'a> {
        Deciding { contents, correcting: Correcting::default(), outcome: Outcome::default() }
    }

    fn note(&mut self, pick: &Pick, done: Result<i64, NotDone>) {
        match done {
            Ok(id) => self.outcome.done.push(id),
            Err(why) => self.outcome.not_done.push((pick.clone(), why)),
        }
    }

    /// The next one no decision has.
    fn number(&self) -> i64 {
        let last = |of: &BTreeMap<i64, Correction>| of.last_key_value().map_or(0, |(id, _)| *id);
        last(&self.contents.corrections).max(last(&self.correcting.corrections)).max(self.contents.unread_decision) + 1
    }

    fn decided(&self, id: i64) -> Result<Correction, NotDone> {
        let decided = self.correcting.corrections.get(&id).or_else(|| self.contents.corrections.get(&id));
        decided.cloned().ok_or(NotDone::Unknown)
    }

    /// What its bucket holds, if that is there and can be read.
    fn held(&self, correction: &Correction) -> Option<TokenCounts> {
        let slot = correction.line.slot();
        let held = self.contents.sessions.get(&correction.session).and_then(|spent| spent.buckets.get(&slot)).map(|bucket| &bucket.tokens);
        self.correcting.buckets.get(&(correction.session.clone(), slot)).or(held).cloned()
    }

    /// It was proven when it was offered: that needs no second proof.
    fn apply_decided(&mut self, id: i64) -> Result<i64, NotDone> {
        let correction = self.decided(id)?;
        match correction.decision {
            Decision::Applied => Ok(id),
            Decision::Kept | Decision::Undone => self.take_away(id, Correction { decision: Decision::Applied, ..correction }),
        }
    }

    fn take_away(&mut self, id: i64, correction: Correction) -> Result<i64, NotDone> {
        let line = &correction.line.tokens;
        let held = self.held(&correction).filter(|held| holds(held, line)).ok_or(NotDone::NotHeld)?;
        self.write(id, correction.clone(), moved(&held, line, -1.0));
        Ok(id)
    }

    fn put_back(&mut self, id: i64) -> Result<i64, NotDone> {
        let correction = self.decided(id)?;
        if correction.decision != Decision::Applied {
            return Ok(id);
        }
        let held = self.held(&correction).ok_or(NotDone::NoBucket)?;
        let tokens = moved(&held, &correction.line.tokens, 1.0);
        self.write(id, Correction { decision: Decision::Undone, ..correction }, tokens);
        Ok(id)
    }

    fn write(&mut self, id: i64, correction: Correction, tokens: TokenCounts) {
        let session = correction.session.clone();
        self.correcting.anew.insert((session.clone(), correction.line.model.clone()));
        self.correcting.buckets.insert((session, correction.line.slot()), tokens);
        self.correcting.corrections.insert(id, correction);
    }
}

/// `held` with `by` added to it, or taken off it. A kind `by` has nothing of
/// is left as it is written.
fn moved(held: &TokenCounts, by: &TokenCounts, sign: f64) -> TokenCounts {
    let mut tokens = held.clone();
    for kind in TOKEN_KINDS {
        if let Some(by) = by.get(kind).filter(|by| *by > 0.0) {
            tokens.set(kind, Some(held.get(kind).unwrap_or(0.0) + sign * by));
        }
    }
    tokens
}
