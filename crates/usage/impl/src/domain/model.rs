//! The ledger's vocabulary, shaped as the webview speaks it (camelCase).

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::domain::places::Identity;
use crate::domain::pricing::CostBasis;

/// Token counters, by kind. Each one is optional: a row reports the kinds it
/// has. Counts are kept as the JSON numbers they arrive as.
///
/// The classes are the canonical ones every agent's usage is mapped into
/// before it is booked: `input` is FRESH input (neither read from nor
/// written to a cache), `output` is everything billed as output — reasoning
/// included, `reasoning` being a share of it shown on its own — and `total`
/// is the sum of the billed classes.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "usage/")]
pub struct TokenCounts {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub input: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub output: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub cache_read: Option<f64>,
    /// Cache writes held for five minutes — the default write.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub cache_write: Option<f64>,
    /// Cache writes held for an hour (Anthropic), billed at their own rate.
    #[serde(default, rename = "cacheWrite1h", skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub cache_write_1h: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub reasoning: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub total: Option<f64>,
}

/// Every counter kind, in one order — the one list every walk over the kinds
/// goes through.
pub const TOKEN_KINDS: [TokenKind; 7] = [
    TokenKind::Input,
    TokenKind::Output,
    TokenKind::CacheRead,
    TokenKind::CacheWrite,
    TokenKind::CacheWrite1h,
    TokenKind::Reasoning,
    TokenKind::Total,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenKind {
    Input,
    Output,
    CacheRead,
    CacheWrite,
    CacheWrite1h,
    Reasoning,
    Total,
}

impl TokenCounts {
    pub fn get(&self, kind: TokenKind) -> Option<f64> {
        match kind {
            TokenKind::Input => self.input,
            TokenKind::Output => self.output,
            TokenKind::CacheRead => self.cache_read,
            TokenKind::CacheWrite => self.cache_write,
            TokenKind::CacheWrite1h => self.cache_write_1h,
            TokenKind::Reasoning => self.reasoning,
            TokenKind::Total => self.total,
        }
    }

    pub fn set(&mut self, kind: TokenKind, value: Option<f64>) {
        let slot = match kind {
            TokenKind::Input => &mut self.input,
            TokenKind::Output => &mut self.output,
            TokenKind::CacheRead => &mut self.cache_read,
            TokenKind::CacheWrite => &mut self.cache_write,
            TokenKind::CacheWrite1h => &mut self.cache_write_1h,
            TokenKind::Reasoning => &mut self.reasoning,
            TokenKind::Total => &mut self.total,
        };
        *slot = value;
    }

    /// Whether no kind counts anything.
    pub fn is_empty(&self) -> bool {
        TOKEN_KINDS
            .iter()
            .all(|kind| self.get(*kind).is_none_or(|value| value == 0.0))
    }

    /// Add `other` kind by kind; a kind absent on both sides stays absent.
    pub fn add(&mut self, other: &TokenCounts) {
        for kind in TOKEN_KINDS {
            if let Some(more) = other.get(kind) {
                self.set(kind, Some(self.get(kind).unwrap_or(0.0) + more));
            }
        }
    }

    /// The prompt a call sent: everything it read, fresh or cached — what a
    /// long-context threshold is measured against.
    pub fn prompt(&self) -> f64 {
        self.input.unwrap_or(0.0)
            + self.cache_read.unwrap_or(0.0)
            + self.cache_write.unwrap_or(0.0)
            + self.cache_write_1h.unwrap_or(0.0)
    }

    /// The sum of the billed classes — the row's total.
    pub fn billed(&self) -> f64 {
        self.prompt() + self.output.unwrap_or(0.0)
    }
}

/// One of something for each class tokens are billed in and shown by:
/// reasoning is a share of the output, and the two kinds of cache write are
/// one class.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "usage/", rename = "TokenClasses")]
pub struct Classes<T> {
    pub input: T,
    pub output: T,
    pub cache_writes: T,
    pub cache_reads: T,
}

impl<T> Classes<T> {
    /// Each class of this one with the same class of `other`.
    pub fn with<U, V>(self, other: Classes<U>, each: impl Fn(T, U) -> V) -> Classes<V> {
        Classes {
            input: each(self.input, other.input),
            output: each(self.output, other.output),
            cache_writes: each(self.cache_writes, other.cache_writes),
            cache_reads: each(self.cache_reads, other.cache_reads),
        }
    }
}

impl Classes<f64> {
    pub fn total(&self) -> f64 {
        self.without_reads() + self.cache_reads
    }

    /// What the calls did, beside what they read back from the cache.
    pub fn without_reads(&self) -> f64 {
        self.input + self.output + self.cache_writes
    }
}

impl From<&TokenCounts> for Classes<f64> {
    /// A count below zero counts nothing, as it costs nothing.
    fn from(tokens: &TokenCounts) -> Classes<f64> {
        let count = |kind| tokens.get(kind).unwrap_or(0.0).max(0.0);
        Classes {
            input: count(TokenKind::Input),
            output: count(TokenKind::Output),
            cache_writes: count(TokenKind::CacheWrite) + count(TokenKind::CacheWrite1h),
            cache_reads: count(TokenKind::CacheRead),
        }
    }
}

/// One provider API call's tokens, in the canonical classes (see
/// [`TokenCounts`]). Every class is a count; an agent that does not report
/// one sends 0.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export, export_to = "usage/")]
pub struct CallTokens {
    pub input: f64,
    pub cache_read: f64,
    pub cache_write: f64,
    #[serde(rename = "cacheWrite1h")]
    #[ts(as = "Option<f64>", optional)]
    pub cache_write_1h: f64,
    pub output: f64,
    #[ts(as = "Option<f64>", optional)]
    pub reasoning: f64,
}

impl CallTokens {
    /// As ledger counters, every class present and the total the sum of the
    /// billed ones.
    pub fn counts(&self) -> TokenCounts {
        let finite = |value: f64| if value.is_finite() && value > 0.0 { value } else { 0.0 };
        let mut counts = TokenCounts {
            input: Some(finite(self.input)),
            output: Some(finite(self.output)),
            cache_read: Some(finite(self.cache_read)),
            cache_write: Some(finite(self.cache_write)),
            cache_write_1h: Some(finite(self.cache_write_1h)),
            reasoning: Some(finite(self.reasoning)),
            total: None,
        };
        counts.total = Some(counts.billed());
        counts
    }
}

/// One provider API call, as an agent's plugin reported it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "usage/")]
pub struct UsageCall {
    /// Unique within the agent: claude's `message.id`, codex's
    /// `response_id`, opencode's step id, or a file position for an agent
    /// with no id of its own.
    pub id: String,
    /// When the call happened, unix ms — the record's own time.
    pub at: f64,
    /// Who served it, as the agent says: the maker, or a reseller the price
    /// journal resolves to the maker.
    pub provider: String,
    pub model: String,
    /// The catalogue's name for the service-tier mode it ran in ("fast");
    /// absent for the standard tier.
    #[serde(default)]
    #[ts(optional)]
    pub mode: Option<String>,
    pub tokens: CallTokens,
    /// Set when this is no single call but the agent's own running total of
    /// what the session spent on the model — see [`Tally`].
    #[serde(default)]
    #[ts(optional)]
    pub tally: Option<Tally>,
}

/// What makes a reported "call" a running total: the agent's own count of
/// everything the session spent on one model since `began` — its calls,
/// and what no call record shows (claude's compaction, away summaries,
/// titles). The same id every time for one count; the ledger books what the
/// total adds over the calls it booked for the session in between.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "usage/")]
pub struct Tally {
    /// When the count started, unix ms: it ran from zero then.
    pub began: f64,
}

impl UsageCall {
    /// The key the call's usage is booked under: `<provider>/<model>`.
    pub fn booked_model(&self) -> String {
        format!("{}/{}", self.provider, self.model)
    }
}

/// A git worktree a pane worked in.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "usage/")]
pub struct Worktree {
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub branch: Option<String>,
    pub repo: String,
}

/// The KeepDeck team a pane was on when its calls were booked — or that it
/// was on none. Recorded EITHER way, so a pane on no team is a fact and not
/// a gap: only a place stored before teams were recorded carries no team
/// field at all, and only that is left for history to infer. A member names
/// the team's id, its name at the time — a renamed or disbanded team still
/// reads as what it was called when the money was spent — and the role. Of
/// one that was not recorded but found out later only the name is known: its
/// id and role are empty, and `inferred` says from what.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "usage/")]
pub enum TeamPlace {
    None,
    Member {
        id: String,
        name: String,
        role: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        inferred: Option<InferredBy>,
    },
}

/// What told the team of usage that was stored without one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "usage/")]
pub enum InferredBy {
    /// The session journal, which had bound the session to it.
    Journal,
    /// The branch the usage happened on, which was the team's then.
    Branch,
}

/// Where usage happened: the deck's facts about the pane, read back whole and
/// never queried.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "usage/")]
pub struct Place {
    pub workspace_id: String,
    pub workspace_name: String,
    pub workspace_cwd: String,
    pub pane_id: String,
    pub pane_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub worktree: Option<Worktree>,
    /// Absent only in a place stored before teams were recorded — which reads
    /// back unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub team: Option<TeamPlace>,
}

/// One row of the ledger as the webview reads it: either one booked event
/// (`count` 1) or a compacted bucket of a session's events. Its fields are an
/// event's, so every derivation reads both alike.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "usage/")]
pub struct LedgerRow {
    pub event_id: String,
    pub occurred_at: f64,
    pub captured_at: f64,
    pub agent: String,
    /// The booked `<provider>/<model>` key. One model may have several:
    /// [`crate::domain::models::key`] tells which are the same.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub model: Option<String>,
    /// The catalogue's name for the model, when it knows the model.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub model_name: Option<String>,
    pub workspace_id: String,
    pub workspace_name: String,
    pub workspace_cwd: String,
    /// What tells its workspace from every other.
    pub workspace_identity: Identity,
    pub pane_id: String,
    pub pane_name: String,
    pub session_id: String,
    pub root_session_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub worktree: Option<Worktree>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub team: Option<TeamPlace>,
    pub tokens: TokenCounts,
    /// Priced from the journal as the row is served; absent when unpriced.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub cost_usd: Option<f64>,
    /// What the row's cache reads saved against fresh input, at the same
    /// price — an estimate; absent when unpriced.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub saved_usd: Option<f64>,
    pub cost_basis: CostBasis,
    pub count: u32,
    pub calls: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_stored_before_teams_reads_back_with_none_and_is_not_on_no_team() {
        let old = r#"{"workspaceId":"ws","workspaceName":"W","workspaceCwd":"/w","paneId":"p","paneName":"claude"}"#;
        let place: Place = serde_json::from_str(old).unwrap();
        assert_eq!(place.team, None);
        assert_eq!(serde_json::to_string(&place).unwrap(), old);
    }

    /// Those of a store that exists already.
    #[test]
    fn a_team_is_written_with_the_place_and_so_is_that_there_was_none() {
        let written = |team: TeamPlace| {
            let place = Place {
                workspace_id: "ws".into(),
                workspace_name: "W".into(),
                workspace_cwd: "/w".into(),
                pane_id: "p".into(),
                pane_name: "claude".into(),
                worktree: None,
                team: Some(team),
            };
            let stored = serde_json::to_value(&place).unwrap();
            assert_eq!(serde_json::from_value::<Place>(stored.clone()).unwrap(), place);
            stored["team"].clone()
        };
        assert_eq!(written(TeamPlace::None), serde_json::json!({ "kind": "none" }));
        let member = |inferred| TeamPlace::Member { id: "t".into(), name: "api".into(), role: "lead".into(), inferred };
        assert_eq!(written(member(None)), serde_json::json!({ "kind": "member", "id": "t", "name": "api", "role": "lead" }));
        assert_eq!(written(member(Some(InferredBy::Journal)))["inferred"], "journal");
    }

    #[test]
    fn what_a_row_counted_is_told_in_the_classes_it_is_billed_in() {
        let tokens = TokenCounts {
            input: Some(10.0),
            output: Some(6.0),
            cache_read: Some(400.0),
            cache_write: Some(3.0),
            cache_write_1h: Some(5.0),
            reasoning: Some(4.0),
            total: Some(424.0),
        };
        let classes = Classes::from(&tokens);
        assert_eq!(classes, Classes { input: 10.0, output: 6.0, cache_writes: 8.0, cache_reads: 400.0 }, "reasoning is in the output");
        assert_eq!((classes.total(), classes.without_reads()), (tokens.billed(), 24.0));
        let odd = TokenCounts { input: Some(-1.0), output: Some(2.0), ..TokenCounts::default() };
        assert_eq!(Classes::from(&odd), Classes { output: 2.0, ..Classes::default() });
    }
}
