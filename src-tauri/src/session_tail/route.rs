//! The wire builders and the two-channel routing decision: a drained event
//! becomes an agent report, a status report (interrupt markers), or nothing.
//! Pure — the module this file's callers emit through owns the Tauri side.

use serde_json::json;

use super::dialects::{TailedEvent, CARRIED_RECORD};
use crate::bridge::Report;

/// The transport keys `wrap` writes and `route` reads back. One set of
/// names on purpose: `Value` indexing on a missing key yields `Null`, not
/// an error, so a rename drifting between the two functions would silently
/// classify every interrupt as an agent report.
const EVENT_KEY: &str = "event";
const CATCH_UP_KEY: &str = "catchUp";
const SUBAGENT_KEY: &str = "subagent";
const BATCH: &str = "store.batch";

/// Publish one root-file drain's status records atomically. The caller has
/// already separated usage, subagent files and replays. No record is read
/// for meaning here; the plugin still normalizes each one in file order.
pub(super) fn batch_status(reports: Vec<Report>) -> Option<Report> {
    let mut reports = reports.into_iter();
    let mut first = reports.next()?;
    let rest: Vec<_> = reports.collect();
    if rest.is_empty() {
        return Some(first);
    }
    let mut records = vec![first.payload[EVENT_KEY]["record"].take()];
    records.extend(
        rest.into_iter()
            .map(|mut report| report.payload[EVENT_KEY]["record"].take()),
    );
    first.payload[EVENT_KEY] = json!({ "type": BATCH, "records": records, "lane": "status" });
    // Each record keeps its own source timestamp. A batch has no single one.
    if let Some(body) = first.payload.as_object_mut() {
        body.remove("sourceAt");
        body.remove("sourceMtimeMs");
    }
    Some(first)
}

/// Who a tail reports for: the pane, its agent, and the session whose store
/// the tail follows. No secret: the tail is the deck's own reader of the
/// store, and nothing it reports crossed a door.
pub(super) struct Origin<'a> {
    pub pane_id: &'a str,
    pub agent: &'a str,
    pub session: &'a str,
}

/// Wrap one session-file event into the bridge's wire shape. `agent`,
/// `session` and `catchUp` are HOST-owned transport keys on the payload:
/// `session` is the session the tail was armed for — what a report's calls
/// are booked under, even when it lands after the pane moved on — and
/// `catchUp` marks events replayed from the EXISTING file (arm-time drain, or
/// a rotated poll tick) — the store must not let a replay outrank live data.
/// `subagent` marks a record of a subagent's own file: its numbers count for
/// the pane, but they say nothing of the main conversation's context.
pub(super) fn wrap(origin: &Origin, event: TailedEvent, catch_up: bool) -> Report {
    let mut payload = json!({
        "agent": origin.agent,
        "session": origin.session,
        EVENT_KEY: event.payload,
        CATCH_UP_KEY: catch_up,
    });
    if !event.root {
        payload[SUBAGENT_KEY] = json!(true);
    }
    if let Some(source_at) = event.source_at {
        payload["sourceAt"] = json!(source_at);
    }
    if let Some(source_mtime_ms) = event.source_mtime_ms {
        payload["sourceMtimeMs"] = json!(source_mtime_ms);
    }
    if let Some(source_ref) = event.source_ref {
        payload["sourceRef"] = json!(source_ref);
    }
    // The tailer is the deck's own reader of the store: no process of the
    // pane speaks here.
    Report {
        pane_id: origin.pane_id.to_string(),
        reporter: None,
        payload,
    }
}

/// Where one wrapped report goes.
#[derive(Debug, PartialEq)]
pub(super) enum Routed {
    /// A report of the agent → `deck://agent/report`.
    Report(Report),
    /// A carried status record → `deck://agent/status`, reshaped to the
    /// status payload the plugin normalizers read. A replay of the existing
    /// file rides as a `reconcile`, which may only end a turn.
    Status(Report),
}

/// Route one wrapped report. An interrupt marker is a STATUS edge, not
/// an agent report — it moves channels with the same correlation, keeping its source
/// time so the tracker can drop a marker that predates the turn it would
/// end. Everything else is an agent report, catch-up or live alike.
pub(super) fn route(report: Report) -> Routed {
    // A record a dialect asked to have carried is not this side's reading of
    // anything — it travels as itself, and what it MEANS is applied by the
    // plugin that named it. It rides the status channel because that is the
    // only channel a dialect answers on today.
    //
    // This used to branch on `session.interrupt`, a word this side minted
    // after deciding for itself what a transcript line meant. Both agents
    // that had such a line now read their own, so nothing mints it and the
    // branch is gone with them.
    let is_batch = report.payload[EVENT_KEY]["type"] == BATCH;
    if report.payload[EVENT_KEY]["type"] != CARRIED_RECORD && !is_batch {
        return Routed::Report(report);
    }
    // The lane the dialect DECLARED. A record about the numbers — the pane's
    // live gauges, or a call it made — rides the agent report channel and keeps the
    // wrapper it came in: its normalizer reads the whole envelope, its place
    // in the store and catch-up mark included.
    let lane = &report.payload[EVENT_KEY]["lane"];
    if lane == "usage" || lane == "calls" {
        return Routed::Report(report);
    }
    // A status record from a replay — the file as it was when the tail
    // armed, or re-read whole after a rotation — describes turns that may
    // have ended before this deck was looking. Live, it could end the turn
    // running now or start one long over; so it is marked: decoder
    // metadata as context only, a turn boundary as a RECONCILE, which the
    // tracker may use only to end a turn it still shows running, and only
    // when nothing started after that ending.
    let catch_up = report.payload[CATCH_UP_KEY] == true;
    let context_only = catch_up && report.payload[EVENT_KEY]["replayContext"] == true;
    let reconcile = catch_up && !context_only;
    let mut body = if is_batch {
        json!({ "agent": report.payload["agent"], "kind": BATCH,
            "records": report.payload[EVENT_KEY]["records"] })
    } else {
        json!({ "agent": report.payload["agent"], "kind": CARRIED_RECORD,
            "record": report.payload[EVENT_KEY]["record"] })
    };
    // The session whose store said it: a record still on its way after the
    // pane moved on speaks for the conversation it left.
    for key in ["session", "sourceAt", "sourceMtimeMs"] {
        if !report.payload[key].is_null() {
            body[key] = report.payload[key].clone();
        }
    }
    if context_only {
        body["contextOnly"] = json!(true);
    }
    if reconcile {
        body["reconcile"] = json!(true);
    }
    Routed::Status(Report {
        pane_id: report.pane_id,
        reporter: report.reporter,
        payload: body,
    })
}

#[cfg(test)]
mod tests {
    use super::super::dialects::SourceTimestamp;
    use super::*;

    fn origin<'a>(pane_id: &'a str, agent: &'a str) -> Origin<'a> {
        Origin { pane_id, agent, session: "ses-1" }
    }

    fn event(payload: serde_json::Value) -> TailedEvent {
        TailedEvent {
            payload,
            source_at: Some(SourceTimestamp::Iso("2026-08-01T10:00:00Z".into())),
            source_mtime_ms: Some(1234),
            source_ref: None,
            root: true,
            slot: Some(0),
            links: false,
        }
    }

    // A call is about the numbers: it rides the agent report channel, and keeps its
    // place in the store for the plugin that needs it as an id.
    #[test]
    fn a_call_rides_the_report_channel_with_its_place() {
        let mut call = event(serde_json::json!({
            "type": CARRIED_RECORD, "record": {}, "lane": "calls",
            "context": { "payload.model": "gpt-6.1-sol" }
        }));
        call.source_ref = Some(super::super::dialects::SourceRef { file: "/r.jsonl".into(), offset: 42 });
        let Routed::Report(report) = route(wrap(&origin("pane", "codex"), call, false)) else {
            panic!("a call is usage, never status");
        };
        // The session the tail follows: what the call is booked under, even
        // when the report lands after the pane moved to another session.
        assert_eq!(report.payload["session"], "ses-1");
        assert_eq!(report.payload["sourceRef"]["offset"], 42);
        assert_eq!(report.payload["sourceRef"]["file"], "/r.jsonl");
        assert_eq!(report.payload["event"]["context"]["payload.model"], "gpt-6.1-sol");
    }

    // The two-channel decision itself — a typo in either literal or a
    // reshaped wrap() would silently send interrupts down the agent report channel,
    // where the usage normalizers drop them and the pane never leaves
    // "working" after an Esc.
    #[test]
    fn routes_usage_through_and_interrupts_to_status_with_provenance() {
        let usage = wrap(
            &origin("pane-1", "codex"),
            event(serde_json::json!({ "type": "token_count" })),
            false,
        );
        assert!(matches!(route(usage), Routed::Report(_)));

        let carried = wrap(
            &origin("pane-1", "codex"),
            event(serde_json::json!({
                "type": CARRIED_RECORD,
                "record": { "timestamp": "2026-08-01T10:00:00Z", "payload.type": "turn_aborted" },
            })),
            false,
        );
        let Routed::Status(status) = route(carried) else {
            panic!("a carried record must switch channels");
        };
        assert_eq!(status.pane_id, "pane-1");
        assert_eq!(status.payload["agent"], "codex");
        assert_eq!(status.payload["kind"], CARRIED_RECORD);
        assert_eq!(status.payload["session"], "ses-1");
        // The record travels whole and unread: this side does not know that
        // any of it is an abort.
        assert_eq!(status.payload["record"]["payload.type"], "turn_aborted");
        // The marker's own time survives the reshape — the tracker's
        // stale-marker guard depends on it.
        assert_eq!(status.payload["sourceAt"], "2026-08-01T10:00:00Z");
        assert_eq!(status.payload["sourceMtimeMs"], 1234);
    }

    #[test]
    fn a_replayed_status_record_rides_as_a_reconcile() {
        // A record read out of the EXISTING file describes a turn that may
        // have ended before this deck was looking. It reaches the channel
        // marked, so the tracker can only use it to end a turn still shown
        // running — never as if it had just happened.
        let replay = wrap(
            &origin("pane-1", "claude"),
            event(serde_json::json!({
                "type": CARRIED_RECORD,
                "record": { "interruptedMessageId": "msg-1" },
            })),
            true,
        );
        let Routed::Status(report) = route(replay) else {
            panic!("a replayed status record is a reconcile, not lost")
        };
        assert_eq!(report.payload["reconcile"], true);
        assert!(report.payload.get("contextOnly").is_none());
        assert_eq!(report.payload["record"]["interruptedMessageId"], "msg-1");
    }

    #[test]
    fn a_drain_keeps_status_order_and_routing_atomic() {
        let reports = ["abort", "accepted"]
            .into_iter()
            .map(|kind| {
                wrap(
                    &origin("pane-1", "agent"),
                    event(json!({
                        "type": CARRIED_RECORD, "lane": "status", "record": { "kind": kind },
                    })),
                    false,
                )
            })
            .collect();
        let report = batch_status(reports).unwrap();
        let Routed::Status(status) = route(report) else {
            panic!("expected status batch")
        };
        assert_eq!(status.pane_id, "pane-1");
        assert_eq!(
            status.payload,
            json!({ "agent": "agent", "kind": BATCH, "session": "ses-1",
            "records": [{ "kind": "abort" }, { "kind": "accepted" }] })
        );
    }
}
