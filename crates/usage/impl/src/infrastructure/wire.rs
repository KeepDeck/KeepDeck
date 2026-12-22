//! What the page and the ledger say to each other.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;

use crate::domain::awards::standing::Award;
use crate::domain::digest::Digest;
use crate::domain::figures::ask::Answer;
use crate::domain::figures::spans::Date;
use crate::domain::files;
use crate::domain::ledger::{NoBackup, Session, Status, Trouble, TroubleCode};
use crate::domain::model::{LedgerRow, Place, UsageCall};
use crate::domain::repair::decided::{NotDone, NotNow, Outcome, Pick};
use crate::domain::repair::SessionFile;
use crate::infrastructure::ledger::restore::BackupKind;
use crate::infrastructure::LOG;

/// Calls a pane's agent reported, as the page heard them.
#[derive(Clone, Debug, PartialEq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "usage/")]
pub struct CallReport {
    pub agent: String,
    /// The session the report names.
    pub named: Option<String>,
    /// The session the pane holds as it came.
    pub held: Option<String>,
    pub place: Place,
    /// When it came, unix ms.
    pub at: f64,
    pub calls: Vec<UsageCall>,
}

/// The reports of one message, each call read by itself: one that cannot be
/// read costs neither its report's other calls nor the other panes theirs.
/// The log names whose it was, and nothing of what it said.
pub fn readable(reports: Vec<Value>) -> Vec<CallReport> {
    let read = reports.into_iter().filter_map(|report| {
        let agent = report["agent"].as_str().unwrap_or("unknown").to_owned();
        let pane = report["place"]["paneId"].as_str().unwrap_or("unknown").to_owned();
        let read = report_of(report);
        match &read {
            Some((_, 0)) => {}
            Some((_, unread)) => log::warn!(target: LOG, "{unread} calls {agent} reported in pane {pane} cannot be read and are not booked"),
            None => log::warn!(target: LOG, "a report of {agent} in pane {pane} cannot be read and is not booked"),
        }
        read.map(|(report, _)| report)
    });
    read.collect()
}

/// The report with the calls that can be read, and how many cannot.
fn report_of(mut report: Value) -> Option<(CallReport, usize)> {
    let Value::Array(calls) = report.get_mut("calls")?.take() else { return None };
    report["calls"] = Value::Array(Vec::new());
    let mut report: CallReport = serde_json::from_value(report).ok()?;
    let reported = calls.len();
    report.calls = calls.into_iter().filter_map(|call| serde_json::from_value(call).ok()).collect();
    let unread = reported - report.calls.len();
    Some((report, unread))
}

/// A copy the history can go back to.
#[derive(Clone, Debug, PartialEq, Serialize, TS)]
#[ts(export, export_to = "usage/", rename = "UsageBackup")]
pub struct BackupForm {
    pub name: String,
    #[ts(type = "number")]
    pub bytes: u64,
    /// When it was last written to, in ms.
    pub at: f64,
    /// None of a file KeepDeck did not make.
    pub kind: Option<BackupKind>,
    /// The words of the command that does it, the program first.
    pub command: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[ts(export, export_to = "usage/")]
pub enum UsageTold {
    Ledger(LedgerTold),
    /// Tell the user that they won these, and answer by this attempt which of
    /// them were shown.
    Won {
        #[ts(type = "number")]
        attempt: u64,
        awards: Vec<Award>,
    },
    /// Tell the user how the last week went, and answer by this attempt
    /// whether it was shown.
    WeekOver {
        #[ts(type = "number")]
        attempt: u64,
        digest: Box<DigestForm>,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, TS)]
#[ts(export, export_to = "usage/", rename = "UsageDigest")]
pub struct DigestForm {
    /// The Monday of the week.
    pub week: Date,
    /// What it cost, against the week before.
    pub totals: Answer,
    /// The model that cost the most, first and alone.
    pub models: Answer,
    /// Some usage could not be counted yet.
    pub incomplete: bool,
}

impl From<Digest> for DigestForm {
    fn from(digest: Digest) -> DigestForm {
        let Digest { week, totals, models, incomplete } = digest;
        DigestForm { week: Date(week), totals, models, incomplete }
    }
}

/// How the ledger stands, and what of it changed since the last message.
#[derive(Clone, Debug, PartialEq, Serialize, TS)]
#[ts(export, export_to = "usage/")]
pub struct LedgerTold {
    pub status: StatusForm,
    /// The state the figures are answered from as of now; higher whenever a
    /// figure may read otherwise, and 0 before there is any.
    #[ts(type = "number")]
    pub rev: u64,
    pub change: Option<Change>,
}

#[derive(Clone, Debug, PartialEq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[ts(export, export_to = "usage/", rename = "LedgerChange")]
pub enum Change {
    /// All there is, in the place of whatever the page has.
    All {
        rows: Vec<LedgerRow>,
        /// False when the store left out history it could not read.
        complete: bool,
        /// Since when usage is booked per model, unix ms; rows before it
        /// count each session as one sum.
        per_model_since: Option<f64>,
    },
    /// These rows, each in the place of the one with its id.
    Rows { rows: Vec<LedgerRow> },
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "usage/", rename = "LedgerStatus")]
pub struct StatusForm {
    /// Nothing was loaded yet: there are no figures, not none.
    pub loading: bool,
    /// Why the store cannot be used at the moment.
    pub trouble: Option<TroubleForm>,
    /// Why there is no good copy of the store as it was, so that it was left
    /// unchanged.
    pub limited: Option<LimitedForm>,
    /// Batches that are not booked yet and wait for longer than usual.
    pub delayed: usize,
    /// Rows and batches set aside, which no figure holds.
    #[ts(type = "number")]
    pub held_back: u64,
    pub files: FilesForm,
}

/// What is wrong with each of the small files beside the store.
#[derive(Clone, Debug, Default, PartialEq, Serialize, TS)]
#[ts(export, export_to = "usage/", rename = "UsageFiles")]
pub struct FilesForm {
    pub awards: Option<FileTroubleForm>,
    pub digest: Option<FileTroubleForm>,
    pub activity: Option<FileTroubleForm>,
}

#[derive(Clone, Debug, PartialEq, Serialize, TS)]
#[serde(tag = "code", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[ts(export, export_to = "usage/", rename = "UsageFileTrouble")]
pub enum FileTroubleForm {
    /// It cannot be read, or a copy that is needed: nothing is written either.
    Unreadable,
    /// It is not written.
    NotWritten,
    /// It is written, and the copy beside it is not.
    NoCopy,
    /// It was not understood, and lies under this name.
    Damaged { kept_as: String },
}

impl From<files::Trouble> for FileTroubleForm {
    fn from(trouble: files::Trouble) -> FileTroubleForm {
        match trouble {
            files::Trouble::Unreadable => FileTroubleForm::Unreadable,
            files::Trouble::NotWritten => FileTroubleForm::NotWritten,
            files::Trouble::NoCopy => FileTroubleForm::NoCopy,
            files::Trouble::Damaged { kept_as } => FileTroubleForm::Damaged { kept_as },
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, TS)]
#[serde(tag = "code", rename_all = "camelCase")]
#[ts(export, export_to = "usage/", rename = "LedgerTrouble")]
pub enum TroubleForm {
    /// A newer build made it.
    Newer,
    /// It is gone, and these copies of it are there.
    Gone { copies: String },
    /// There is no room to write.
    Full,
    /// Another program holds it, or kept writing between our writes.
    Busy,
    /// It could not be opened, read or written.
    Refused,
    /// The ledger works no more until the app starts again.
    Stopped,
}

#[derive(Clone, Debug, PartialEq, Serialize, TS)]
#[serde(tag = "code", rename_all = "camelCase")]
#[ts(export, export_to = "usage/", rename = "LedgerLimited")]
pub enum LimitedForm {
    /// Bytes.
    Space {
        #[ts(type = "number")]
        needed: u64,
        #[ts(type = "number")]
        free: u64,
    },
    /// The copy was made and is not the same.
    Unsound,
    Refused,
}

impl From<Trouble> for TroubleForm {
    fn from(Trouble { code, why }: Trouble) -> TroubleForm {
        match code {
            TroubleCode::Newer => TroubleForm::Newer,
            TroubleCode::Gone => TroubleForm::Gone { copies: why },
            TroubleCode::Full => TroubleForm::Full,
            TroubleCode::Busy => TroubleForm::Busy,
            TroubleCode::Refused => TroubleForm::Refused,
        }
    }
}

impl From<NoBackup> for LimitedForm {
    fn from(why: NoBackup) -> LimitedForm {
        match why {
            NoBackup::Space { needed, free } => LimitedForm::Space { needed, free },
            NoBackup::Unsound => LimitedForm::Unsound,
            NoBackup::Refused { .. } => LimitedForm::Refused,
        }
    }
}

impl From<Status> for StatusForm {
    fn from(status: Status) -> StatusForm {
        let Status { loading, trouble, limited, waiting: _, delayed, held_back } = status;
        StatusForm { loading, trouble: trouble.map(Into::into), limited: limited.map(Into::into), delayed, held_back, files: FilesForm::default() }
    }
}

/// The files of a session, read anew for the lines chosen in it.
#[derive(Clone, Debug, PartialEq, Deserialize, TS)]
#[ts(export, export_to = "usage/", rename = "UsageSessionFiles")]
pub struct SessionFilesForm {
    pub session: Session,
    pub files: Vec<SessionFile>,
}

/// What became of a decision on double counts.
#[derive(Clone, Debug, PartialEq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[ts(export, export_to = "usage/", rename = "UsageRepairOutcome")]
pub enum RepairForm {
    Decided {
        /// The numbers of the lines that are as they were wanted.
        #[ts(type = "Array<number>")]
        done: Vec<i64>,
        not_done: Vec<NotDoneForm>,
        /// The copy of the history as it was before.
        copy: Option<String>,
    },
    /// Nothing was changed, as far as is known.
    NotNow { why: NotNowForm },
}

#[derive(Clone, Debug, PartialEq, Serialize, TS)]
#[ts(export, export_to = "usage/", rename = "UsageRepairLeft")]
pub struct NotDoneForm {
    pub pick: Pick,
    pub why: NotDone,
}

#[derive(Clone, Debug, PartialEq, Serialize, TS)]
#[serde(tag = "code", rename_all = "camelCase")]
#[ts(export, export_to = "usage/", rename = "UsageRepairNotNow")]
pub enum NotNowForm {
    /// The store was left as it is: see its status.
    Limited,
    /// No copy of the history could be made first.
    NoCopy { copy: LimitedForm },
    Trouble { trouble: TroubleForm },
    /// Whether it was changed is not known while that is so.
    Unheard { trouble: TroubleForm },
    /// The ledger works no more until the app starts again.
    Stopped,
}

impl From<Outcome> for RepairForm {
    fn from(Outcome { done, not_done, copy }: Outcome) -> RepairForm {
        RepairForm::Decided { done, not_done: not_done.into_iter().map(|(pick, why)| NotDoneForm { pick, why }).collect(), copy }
    }
}

impl From<NotNow> for RepairForm {
    fn from(why: NotNow) -> RepairForm {
        let why = match why {
            NotNow::Limited => NotNowForm::Limited,
            NotNow::NoCopy(why) => NotNowForm::NoCopy { copy: why.into() },
            NotNow::Trouble(trouble) => NotNowForm::Trouble { trouble: trouble.into() },
            NotNow::Unheard(trouble) => NotNowForm::Unheard { trouble: trouble.into() },
        };
        RepairForm::NotNow { why }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::model::TeamPlace;

    #[test]
    fn what_is_told_reads_as_the_page_reads_it() {
        let files = FilesForm { awards: Some(files::Trouble::Damaged { kept_as: "a.bak".into() }.into()), digest: None, activity: Some(files::Trouble::NotWritten.into()) };
        let told = UsageTold::Ledger(LedgerTold { status: StatusForm { files, ..StatusForm::default() }, rev: 3, change: None });
        let status = serde_json::json!({
            "loading": false, "trouble": null, "limited": null, "delayed": 0, "heldBack": 0,
            "files": { "awards": { "code": "damaged", "keptAs": "a.bak" }, "digest": null, "activity": { "code": "notWritten" } },
        });
        assert_eq!(serde_json::to_value(told).unwrap(), serde_json::json!({ "kind": "ledger", "status": status, "rev": 3, "change": null }));
        assert_eq!(serde_json::to_value(UsageTold::Won { attempt: 1, awards: Vec::new() }).unwrap(), serde_json::json!({ "kind": "won", "attempt": 1, "awards": [] }));
    }

    #[test]
    fn a_report_reads_as_the_page_writes_it() {
        let report: CallReport = serde_json::from_str(
            r#"{"agent":"claude","named":null,"held":"s","at":11,
                "place":{"workspaceId":"ws-1","workspaceName":"Deck","workspaceCwd":"/r",
                         "paneId":"p","paneName":"n","worktree":{"path":"/w","branch":"b","repo":"/r"},
                         "team":{"kind":"member","id":"team-1","name":"statistics","role":"lead"}},
                "calls":[{"id":"msg_1","at":9,"provider":"anthropic","model":"claude-opus-5-5","mode":"fast",
                          "tokens":{"input":5,"cacheRead":2,"cacheWrite":1,"cacheWrite1h":3,"output":7}}]}"#,
        )
        .expect("the wire the page sends");
        let call = &report.calls[0];
        assert_eq!((report.named, report.held.as_deref()), (None, Some("s")));
        assert_eq!((call.mode.as_deref(), call.tokens.cache_write_1h), (Some("fast"), 3.0));
        assert_eq!(call.tokens.reasoning, 0.0, "a class the agent does not report is zero");
        assert_eq!(report.place.worktree.as_ref().map(|worktree| worktree.repo.as_str()), Some("/r"));
        assert!(matches!(report.place.team, Some(TeamPlace::Member { name, role, .. }) if name == "statistics" && role == "lead"));
    }

    #[test]
    fn what_cannot_be_read_costs_nothing_else_of_the_message() {
        let call = |id: &str, at: Value| serde_json::json!({ "id": id, "at": at, "provider": "p", "model": "m", "tokens": { "input": 1, "output": 1 } });
        let report = |pane: &str, calls: Vec<Value>| {
            let place = serde_json::json!({ "workspaceId": "w", "workspaceName": "w", "workspaceCwd": "/w", "paneId": pane, "paneName": pane });
            serde_json::json!({ "agent": "claude", "named": null, "held": "s", "place": place, "at": 1, "calls": calls })
        };
        let good = |id: &str| call(id, 1.into());
        let mut nowhere = report("nowhere", vec![good("d")]);
        nowhere["place"] = Value::Null;
        // A time that is no number arrives as null.
        let mixed = report("two", vec![good("b"), call("no time", Value::Null), good("c")]);
        let read = readable(vec![report("one", vec![good("a")]), mixed, nowhere, Value::Null, report("three", vec![good("e")])]);
        let read: Vec<(&str, Vec<&str>)> = read.iter().map(|report| (report.place.pane_id.as_str(), report.calls.iter().map(|call| call.id.as_str()).collect())).collect();
        assert_eq!(read, [("one", vec!["a"]), ("two", vec!["b", "c"]), ("three", vec!["e"])]);
    }

    #[test]
    fn a_missing_store_is_told_with_the_copies_that_are_there() {
        let trouble = Some(Trouble { code: TroubleCode::Gone, why: "usage.sqlite.1.bak".into() });
        let status = StatusForm::from(Status { loading: true, trouble, limited: None, waiting: 3, delayed: 2, held_back: 0 });
        assert_eq!(
            serde_json::to_value(status).unwrap(),
            serde_json::json!({ "loading": true, "trouble": { "code": "gone", "copies": "usage.sqlite.1.bak" }, "limited": null, "delayed": 2, "heldBack": 0 })
        );
    }
}
