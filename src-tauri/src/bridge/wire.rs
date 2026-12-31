//! The bridge's WIRE layer: what an envelope is, and what it means.
//!
//! Format translation and nothing else — no filesystem, no transport, no Tauri.
//! It is also the only part of the bridge anyone outside it needs: the session
//! tailer emits the same shapes for what it recovers from transcripts, so the
//! webview sees one schema per event regardless of which side observed it.
//!
//! Envelopes are data, never code: schema-validated, and logged only after
//! control characters are stripped.

use serde::{Deserialize, Serialize};

/// Bridge protocol version — covers the `KEEPDECK_BRIDGE` env schema AND the
/// envelope schema, incremented on ANY change to either (a plain change
/// counter, plugin-API style). The host accepts the versions it supports;
/// everything else is logged and refused.
///
/// 2 dropped the file lane. Until then `url` was additive and an old reporter
/// that had never heard of it wrote a file instead — which is exactly why the
/// version had to move now: nothing watches for that file any more, so a
/// reporter left behind by an older install would report into nowhere and
/// look alive doing it. Refusing its envelopes is how it says so out loud.
///
/// 3 moved the bridge onto a unix socket, where the kernel names the sender:
/// the variable carries `socket` instead of `url`. A reporter of 2 knows only
/// the address that is no longer handed out, so it cannot reach this door,
/// and its envelopes are refused wherever they land.
pub const BRIDGE_PROTOCOL_VERSION: u64 = 3;

/// Event delivering one session binding to the webview (`src/ipc/sessions.ts`).
pub const SESSION_BOUND_EVENT: &str = "deck://session/bound";

/// Event delivering one report of an agent to the webview (`src/ipc/agentReport.ts`):
/// what it used, what it runs on. Its normalizers take what is theirs.
pub const AGENT_REPORT_EVENT: &str = "deck://agent/report";

/// Event delivering one agent-status report to the webview
/// (`src/ipc/status.ts`).
pub const AGENT_STATUS_EVENT: &str = "deck://agent/status";

/// Event delivering one session unbinding to the webview
/// (`src/ipc/sessions.ts`): the pane's agent left its conversation for none
/// at all — opencode's `/new` before the first prompt — so the pane has no
/// session to resume until the next binding.
pub const SESSION_UNBOUND_EVENT: &str = "deck://session/unbound";

/// Event delivering one companion hello to the webview
/// (`src/ipc/companions.ts`): an in-process reporter announcing itself once,
/// from inside the agent's own process.
pub const COMPANION_HELLO_EVENT: &str = "deck://companion/hello";

/// Event delivering one declined wake to the webview
/// (`src/ipc/companions.ts`): a companion took the pane's doorbell down and
/// its agent would not start the turn the ring asked for.
pub const COMPANION_DECLINED_EVENT: &str = "deck://companion/declined";

/// One message dropped into the inbox. Unknown fields are ignored so
/// reporters may attach diagnostics.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Envelope {
    /// The protocol version the WRITER speaks.
    v: u64,
    /// Message type — the dispatch key.
    #[serde(rename = "type")]
    kind: String,
    /// Correlation: the pane whose spawn armed the reporter.
    #[serde(default)]
    pane_id: String,
    /// Per-spawn secret echoed back by the reporter.
    #[serde(default)]
    token: String,
    /// Type-specific body.
    #[serde(default)]
    payload: serde_json::Value,
}

/// The `session.bound` wire event (see `src/ipc/sessions.ts`). The door has
/// judged where it comes from — the pane's terminal, its bridge secret —
/// before it is emitted, so it carries no secret; with the fields below the
/// webview judges whether the binding is the pane's own session at all.
/// Judging that is the webview's job in the same way the payload's MEANING
/// always was: this side carries and correlates.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionBound {
    pub pane_id: String,
    pub session_id: String,
    /// The session's transcript/rollout file, when the reporter knows it —
    /// what the codex usage tailer follows. Optional: older reporters and
    /// hook payloads without one still bind.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transcript_path: Option<String>,
    /// Which CLI reported this, as the arming site named it. REQUIRED, the
    /// same as on the opaque channels — a binding nobody signs is one every
    /// consumer refuses, so accepting it here would only move the failure a
    /// layer away from its cause.
    pub agent: String,
    /// The CLI's own word for why the session started, verbatim and
    /// unmapped: vocabularies differ per agent, so the normalizer that knows
    /// the agent is the one that can read it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// Which PROCESS reported it — opaque here, and only ever compared for
    /// equality with the one that bound the pane's current generation. The
    /// bridge secret is inherited by a pane's whole process tree; the door
    /// has checked that this process belongs to the sender's own terminal,
    /// and within it this is what tells the pane's agent from a nested run of
    /// it naming itself. Optional: a reporter that cannot name its own
    /// process says nothing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reporter: Option<String>,
    /// What the reporter added about the session — string values only, as
    /// the agent's own binding contribution reads them (API 63): who the CLI
    /// recorded as creating it, for one. Carried, never read here; anything
    /// that is not a string is dropped rather than refusing the binding.
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub facts: std::collections::BTreeMap<String, String>,
}

/// An OPAQUE pane-correlated report — ONE wire shape for every channel that
/// passes its payload through verbatim (`agent.report` → `src/ipc/agentReport.ts`,
/// `agent.status` → `src/ipc/status.ts`). The webview's per-agent
/// normalizers own the payload schema (same division as deck.json: TS owns
/// meaning, Rust owns transport); the bridge guarantees only correlation
/// (the pane, judged at its door) and the dispatch key (`payload.agent`).
/// The session tailer emits the same shape for what it reads of a pane's
/// store.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub pane_id: String,
    /// The process the reporter named, as the door judged it — the one
    /// reading of `payload.reporter`, so the webview's pin compares the
    /// value the door let through, never a second reading of its own. Left
    /// out when it named none, exactly as on [`SessionBound`]: the webview
    /// reads only an absent field as unnamed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reporter: Option<String>,
    pub payload: serde_json::Value,
}

impl Report {
    /// The correlation this report is ASKING on, when it asks at all.
    ///
    /// Read here rather than at a transport, because the field's place in an
    /// envelope is this module's knowledge: a route that reached into the
    /// payload itself would be a second reader of the same shape, free to
    /// disagree with this one the day the shape moves.
    pub(super) fn correlation(&self) -> Option<&str> {
        self.payload
            .get("reply")
            .and_then(|value| value.as_str())
            .filter(|value| !value.is_empty())
    }
}

/// The opaque channels: envelope `type` → the webview event carrying it.
/// A new lane is one row here — validation and delivery are shared, so the
/// correlation contract cannot drift between lanes.
const OPAQUE_CHANNELS: &[(&str, &str)] = &[
    ("agent.report", AGENT_REPORT_EVENT),
    ("agent.status", AGENT_STATUS_EVENT),
    ("companion.hello", COMPANION_HELLO_EVENT),
    ("companion.declined", COMPANION_DECLINED_EVENT),
    ("session.unbound", SESSION_UNBOUND_EVENT),
];

/// One interpreted envelope — the dispatch result `deliver` emits from — and
/// the secret it names, which the door judges and nothing emits.
#[derive(Debug, PartialEq)]
pub(crate) enum Inbound {
    SessionBound {
        bound: SessionBound,
        token: String,
    },
    Opaque {
        event: &'static str,
        report: Report,
        token: String,
    },
}

impl Inbound {
    /// The pane this envelope speaks for.
    pub(super) fn pane(&self) -> &str {
        match self {
            Self::SessionBound { bound, .. } => &bound.pane_id,
            Self::Opaque { report, .. } => &report.pane_id,
        }
    }

    /// Which process says it sent this, when it said — read here, where the
    /// field's place in each shape is known, for the one check that runs
    /// before anything is emitted ([`super::origin`]).
    pub(super) fn reporter(&self) -> Option<String> {
        match self {
            Self::SessionBound { bound, .. } => bound.reporter.clone(),
            Self::Opaque { report, .. } => report.reporter.clone(),
        }
    }

    /// The secret it names: the one its pane's process tree was given for
    /// the bridge.
    pub(super) fn token(&self) -> &str {
        match self {
            Self::SessionBound { token, .. } | Self::Opaque { token, .. } => token,
        }
    }
}

/// One optional string a reporter MAY have included. Absent, null, the wrong
/// type and empty all collapse to `None` — every consumer of these fields
/// already treats "not reported" as one case, and a shell reporter that omits
/// a field and one that emits `""` mean the same thing. Not for the reporter,
/// whose wrong type is not the same as its absence ([`reporter`]).
fn reported(payload: &serde_json::Value, key: &str) -> Option<String> {
    payload
        .get(key)
        .and_then(|value| value.as_str())
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

/// The process an envelope names as its sender. Absent, null and empty name
/// none — a shell reporter that could not tell its process sends `""` — and
/// a string is a name, which the door reads as a process. Anything else is no
/// name at all, and the envelope is malformed rather than read as unnamed: an
/// unnamed sender is admitted from further out than a named one.
fn reporter(payload: &serde_json::Value) -> Result<Option<String>, String> {
    match payload.get("reporter") {
        None | Some(serde_json::Value::Null) => Ok(None),
        Some(serde_json::Value::String(name)) => Ok((!name.is_empty()).then(|| name.clone())),
        Some(_) => Err("its reporter is not a process name".into()),
    }
}

/// The binding's `facts`: its string-valued entries, the rest dropped — a
/// reporter's diagnostic must not cost the pane its binding.
fn facts(payload: &serde_json::Value) -> std::collections::BTreeMap<String, String> {
    payload
        .get("facts")
        .and_then(|value| value.as_object())
        .map(|object| {
            object
                .iter()
                .filter_map(|(key, value)| Some((key.clone(), value.as_str()?.to_string())))
                .collect()
        })
        .unwrap_or_default()
}

/// Parse and dispatch one envelope. The bridge is fed by shell hooks, so
/// anything malformed degrades to a logged reason, never an error path.
/// A NEW value in the open `type` namespace is not a protocol change — v1
/// readers consume-and-log unknown types by design; the version bumps only
/// when the envelope fields or `KEEPDECK_BRIDGE` schema move.
pub(super) fn interpret(content: &str) -> Result<Inbound, String> {
    let envelope: Envelope =
        serde_json::from_str(content).map_err(|_| "not an envelope".to_string())?;
    if envelope.v != BRIDGE_PROTOCOL_VERSION {
        return Err(format!("unsupported protocol version {}", envelope.v));
    }
    match envelope.kind.as_str() {
        "session.bound" => {
            let session_id = envelope
                .payload
                .get("sessionId")
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            // `agent` is required here exactly as it is on the opaque arm
            // below: one decision, one strictness, one file.
            let agent = reported(&envelope.payload, "agent");
            let (Some(agent), false, false, false) = (
                agent,
                envelope.pane_id.is_empty(),
                envelope.token.is_empty(),
                session_id.is_empty(),
            ) else {
                return Err("session.bound with empty fields".into());
            };
            Ok(Inbound::SessionBound {
                bound: SessionBound {
                    transcript_path: reported(&envelope.payload, "transcriptPath"),
                    source: reported(&envelope.payload, "source"),
                    reporter: reporter(&envelope.payload).map_err(|why| format!("session.bound: {why}"))?,
                    facts: facts(&envelope.payload),
                    pane_id: envelope.pane_id,
                    session_id: session_id.to_string(),
                    agent,
                },
                token: envelope.token,
            })
        }
        // One scan, no guard to re-prove: this module's contract is that
        // malformed input degrades to a logged reason, never a panic path.
        kind if let Some((_, event)) = OPAQUE_CHANNELS.iter().find(|(t, _)| *t == kind) => {
            let agent = envelope
                .payload
                .get("agent")
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            if envelope.pane_id.is_empty() || envelope.token.is_empty() || agent.is_empty() {
                return Err(format!("{kind} with empty fields"));
            }
            let reporter = reporter(&envelope.payload).map_err(|why| format!("{kind}: {why}"))?;
            Ok(Inbound::Opaque {
                event,
                report: Report {
                    pane_id: envelope.pane_id,
                    reporter,
                    payload: envelope.payload,
                },
                token: envelope.token,
            })
        }
        other => Err(format!("unknown type \"{}\"", printable(other))),
    }
}

/// Reporter-supplied strings are untrusted — strip control characters and
/// cap length before they reach a log line.
pub(super) fn printable(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).take(80).collect()
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// A well-formed `session.bound` — `agent` included, because a binding
    /// without one is refused and every shipped reporter sends it.
    pub(in crate::bridge) fn envelope(
        v: u64,
        kind: &str,
        pane: &str,
        token: &str,
        session: &str,
    ) -> String {
        serde_json::json!({
            "v": v, "type": kind, "paneId": pane, "token": token,
            "payload": { "sessionId": session, "agent": "claude" },
        })
        .to_string()
    }

    fn report_envelope(pane: &str, token: &str, agent: &str) -> String {
        serde_json::json!({
            "v": BRIDGE_PROTOCOL_VERSION, "type": "agent.report", "paneId": pane, "token": token,
            "payload": { "agent": agent, "statusline": { "rate_limits": { "five_hour": { "used_percentage": 42 } } } },
        })
        .to_string()
    }

    fn status_envelope(pane: &str, token: &str, agent: &str) -> String {
        serde_json::json!({
            "v": BRIDGE_PROTOCOL_VERSION, "type": "agent.status", "paneId": pane, "token": token,
            "payload": { "agent": agent, "event": { "hook_event_name": "Stop", "session_id": "abc" } },
        })
        .to_string()
    }

    #[test]
    fn interprets_a_session_bound_envelope_with_optional_transcript() {
        // Bare binding: no transcript. The envelope-level `agent` is an
        // unknown extra on purpose — `agent` is a PAYLOAD field, so one
        // sitting at envelope level must not be mistaken for the real one.
        let mut value: serde_json::Value =
            serde_json::from_str(&envelope(BRIDGE_PROTOCOL_VERSION,"session.bound", "pane-3", "tok", "abc")).unwrap();
        value["agent"] = "codex".into();
        value["payload"]["agent"] = "claude".into();
        assert_eq!(
            interpret(&value.to_string()),
            Ok(Inbound::SessionBound {
                bound: SessionBound {
                    pane_id: "pane-3".into(),
                    session_id: "abc".into(),
                    transcript_path: None,
                    agent: "claude".into(),
                    source: None,
                    reporter: None,
                    facts: Default::default(),
                },
                token: "tok".into(),
            })
        );
        // With a transcript path — what the codex usage tailer follows.
        value["payload"]["transcriptPath"] = "/x/y.jsonl".into();
        assert_eq!(
            interpret(&value.to_string()),
            Ok(Inbound::SessionBound {
                bound: SessionBound {
                    pane_id: "pane-3".into(),
                    session_id: "abc".into(),
                    transcript_path: Some("/x/y.jsonl".into()),
                    agent: "claude".into(),
                    source: None,
                    reporter: None,
                    facts: Default::default(),
                },
                token: "tok".into(),
            })
        );
        // An empty path is as good as none.
        value["payload"]["transcriptPath"] = "".into();
        let Ok(Inbound::SessionBound { bound, .. }) = interpret(&value.to_string()) else {
            panic!("expected a binding");
        };
        assert_eq!(bound.transcript_path, None);
    }

    #[test]
    fn the_secret_an_envelope_names_is_judged_at_the_door_and_never_emitted() {
        // The door counts it; past the door nothing needs it, and an event
        // that carried it would hand the pane's secret to every listener.
        for content in [
            envelope(BRIDGE_PROTOCOL_VERSION, "session.bound", "pane-3", "tok", "abc"),
            report_envelope("pane-3", "tok", "claude"),
        ] {
            let inbound = interpret(&content).expect("an envelope");
            assert_eq!(inbound.token(), "tok");
            let emitted = match &inbound {
                Inbound::SessionBound { bound, .. } => serde_json::to_value(bound),
                Inbound::Opaque { report, .. } => serde_json::to_value(report),
            }
            .expect("serializes");
            assert!(emitted.get("token").is_none(), "{emitted}");
            assert!(!emitted.to_string().contains("tok\""), "{emitted}");
        }
    }

    // The payload must ride through VERBATIM — the webview's normalizers own
    // its schema, and a lossy bridge would silently strip future fields.
    #[test]
    fn interprets_an_agent_report_passing_the_payload_through() {
        let result = interpret(&report_envelope("pane-7", "tok", "claude"));
        let Ok(Inbound::Opaque {
            event: AGENT_REPORT_EVENT,
            report,
            token,
        }) = result
        else {
            panic!("expected an agent report, got {result:?}");
        };
        assert_eq!(report.pane_id, "pane-7");
        assert_eq!(token, "tok");
        assert_eq!(report.payload["agent"], "claude");
        assert_eq!(
            report.payload["statusline"]["rate_limits"]["five_hour"]["used_percentage"],
            42
        );
    }

    #[test]
    fn rejects_agent_reports_with_missing_correlation_or_agent() {
        assert!(interpret(&report_envelope("", "tok", "claude")).is_err());
        assert!(interpret(&report_envelope("pane-7", "", "claude")).is_err());
        assert!(interpret(&report_envelope("pane-7", "tok", "")).is_err());
        // An agent field of the wrong type is as empty as a missing one.
        let mut value: serde_json::Value =
            serde_json::from_str(&report_envelope("pane-7", "tok", "claude")).unwrap();
        value["payload"]["agent"] = 7.into();
        assert!(interpret(&value.to_string()).is_err());
    }

    // Like an agent report: the payload rides through VERBATIM — the webview's status
    // normalizers own its schema.
    #[test]
    fn interprets_a_status_report_passing_the_payload_through() {
        let result = interpret(&status_envelope("pane-7", "tok", "claude"));
        let Ok(Inbound::Opaque {
            event: AGENT_STATUS_EVENT,
            report,
            token,
        }) = result
        else {
            panic!("expected a status report, got {result:?}");
        };
        assert_eq!(report.pane_id, "pane-7");
        assert_eq!(token, "tok");
        assert_eq!(report.payload["agent"], "claude");
        assert_eq!(report.payload["event"]["hook_event_name"], "Stop");
    }

    // A companion's hello rides the same opaque lane: correlated and checked
    // like any report, its meaning the webview's.
    #[test]
    fn interprets_a_companion_hello_like_any_opaque_report() {
        let envelope = serde_json::json!({
            "v": BRIDGE_PROTOCOL_VERSION,
            "type": "companion.hello",
            "paneId": "pane-7",
            "token": "tok",
            "payload": {"agent": "claude", "reporter": "4242"},
        });
        let result = interpret(&envelope.to_string());
        let Ok(Inbound::Opaque {
            event: COMPANION_HELLO_EVENT,
            report,
            ..
        }) = result
        else {
            panic!("expected a companion hello, got {result:?}");
        };
        assert_eq!(report.payload["reporter"], "4242");
        let mut anonymous = envelope.clone();
        anonymous["payload"]["agent"] = "".into();
        assert!(interpret(&anonymous.to_string()).is_err());
    }

    // So does its word that a ring started no turn: the reason is the
    // agent's, carried through for the log.
    #[test]
    fn interprets_a_declined_wake_like_any_opaque_report() {
        let envelope = serde_json::json!({
            "v": BRIDGE_PROTOCOL_VERSION,
            "type": "companion.declined",
            "paneId": "pane-7",
            "token": "tok",
            "payload": {"agent": "claude", "reporter": "4242", "reason": "stopped"},
        });
        let result = interpret(&envelope.to_string());
        let Ok(Inbound::Opaque {
            event: COMPANION_DECLINED_EVENT,
            report,
            ..
        }) = result
        else {
            panic!("expected a declined wake, got {result:?}");
        };
        assert_eq!(report.payload["reason"], "stopped");
    }

    // What a reporter adds about a session rides to the agent's own binding
    // contribution (API 63): strings kept, anything else dropped — never the
    // binding itself — and nothing serialized when nothing was added.
    #[test]
    fn carries_a_bindings_string_facts_and_drops_the_rest() {
        let with_facts = serde_json::json!({
            "v": BRIDGE_PROTOCOL_VERSION,
            "type": "session.bound",
            "paneId": "pane-7",
            "token": "tok",
            "payload": {
                "sessionId": "s1", "agent": "codex",
                "facts": {"originator": "codex-tui", "count": 3, "nested": {"x": "y"}},
            },
        });
        let Ok(Inbound::SessionBound { bound, .. }) = interpret(&with_facts.to_string()) else {
            panic!("expected a binding");
        };
        assert_eq!(bound.facts.len(), 1);
        assert_eq!(bound.facts["originator"], "codex-tui");
        let json = serde_json::to_value(&bound).unwrap();
        assert_eq!(json["facts"]["originator"], "codex-tui");

        let Ok(Inbound::SessionBound { bound: bare, .. }) = interpret(&envelope(BRIDGE_PROTOCOL_VERSION,"session.bound", "p", "t", "s"))
        else {
            panic!("expected a binding");
        };
        assert!(bare.facts.is_empty());
        assert!(serde_json::to_value(&bare).unwrap().get("facts").is_none());
    }

    // The pane's agent left its conversation for none at all (opencode's
    // `/new`): passed through like any report, verified and applied by the
    // webview — and signed like one, so an unsigned unbinding is refused.
    #[test]
    fn interprets_a_session_unbinding_like_any_opaque_report() {
        let envelope = serde_json::json!({
            "v": BRIDGE_PROTOCOL_VERSION,
            "type": "session.unbound",
            "paneId": "pane-7",
            "token": "tok",
            "payload": {"agent": "opencode", "reporter": "4242"},
        });
        let result = interpret(&envelope.to_string());
        let Ok(Inbound::Opaque {
            event: SESSION_UNBOUND_EVENT,
            report,
            ..
        }) = result
        else {
            panic!("expected a session unbinding, got {result:?}");
        };
        assert_eq!(report.pane_id, "pane-7");
        let mut anonymous = envelope.clone();
        anonymous["payload"]["agent"] = "".into();
        assert!(interpret(&anonymous.to_string()).is_err());
    }

    #[test]
    fn rejects_status_reports_with_missing_correlation_or_agent() {
        assert!(interpret(&status_envelope("", "tok", "claude")).is_err());
        assert!(interpret(&status_envelope("pane-7", "", "claude")).is_err());
        assert!(interpret(&status_envelope("pane-7", "tok", "")).is_err());
    }

    #[test]
    fn rejects_unsupported_versions_and_unknown_types() {
        // 1 is not merely "not current": it is a reporter left behind by an
        // older install, which would have written a file nothing watches. 2
        // is one that knows only the TCP address no longer handed out.
        assert!(interpret(&envelope(1, "session.bound", "p", "t", "s"))
            .is_err_and(|e| e.contains("version 1")));
        assert!(interpret(&envelope(2, "session.bound", "p", "t", "s"))
            .is_err_and(|e| e.contains("version 2")));
        assert!(interpret(&envelope(4, "session.bound", "p", "t", "s"))
            .is_err_and(|e| e.contains("version 4")));
        assert!(interpret(&envelope(BRIDGE_PROTOCOL_VERSION,"session.stopped", "p", "t", "s"))
            .is_err_and(|e| e.contains("session.stopped")));
    }

    #[test]
    fn rejects_garbage_and_empty_fields() {
        assert!(interpret("not json").is_err());
        assert!(interpret("{}").is_err());
        assert!(interpret(&envelope(BRIDGE_PROTOCOL_VERSION,"session.bound", "", "t", "s")).is_err());
        assert!(interpret(&envelope(BRIDGE_PROTOCOL_VERSION,"session.bound", "p", "", "s")).is_err());
        assert!(interpret(&envelope(BRIDGE_PROTOCOL_VERSION,"session.bound", "p", "t", "")).is_err());
    }

    // The webview listens for this exact wire shape — pin it. An unreported
    // optional stays ABSENT (not null) so a listener can tell "the reporter
    // did not say" from any value it might have said.
    #[test]
    fn session_bound_serializes_camel_case() {
        let json = serde_json::to_value(SessionBound {
            pane_id: "pane-3".into(),
            session_id: "abc".into(),
            agent: "claude".into(),
            transcript_path: None,
            source: None,
            reporter: None,
            facts: Default::default(),
        })
        .unwrap();
        assert_eq!(
            json,
            serde_json::json!({
                "paneId": "pane-3",
                "sessionId": "abc",
                "agent": "claude",
            })
        );
        let json = serde_json::to_value(SessionBound {
            pane_id: "pane-3".into(),
            session_id: "abc".into(),
            agent: "claude".into(),
            transcript_path: Some("/x/y.jsonl".into()),
            source: Some("startup".into()),
            reporter: Some("4021".into()),
            facts: Default::default(),
        })
        .unwrap();
        assert_eq!(json["transcriptPath"], "/x/y.jsonl");
        assert_eq!(json["source"], "startup");
        assert_eq!(json["reporter"], "4021");
    }

    // A binding nobody signs is one every consumer refuses, so the bridge
    // refuses it where the opaque channels already do rather than emitting an
    // event whose only outcome is a warn line one layer away.
    #[test]
    fn a_session_bound_without_an_agent_is_refused() {
        let content = serde_json::json!({
            "v": BRIDGE_PROTOCOL_VERSION,
            "type": "session.bound",
            "paneId": "pane-3",
            "token": "tok",
            "payload": { "sessionId": "abc" },
        })
        .to_string();
        assert!(interpret(&content).is_err());
    }

    // What the reporter said reaches the webview unjudged — including a
    // `source` this side has never heard of, because the vocabulary belongs
    // to the agent and the mapping lives with the agent's normalizer.
    #[test]
    fn session_bound_carries_the_reporters_attribution() {
        let content = serde_json::json!({
            "v": BRIDGE_PROTOCOL_VERSION,
            "type": "session.bound",
            "paneId": "pane-3",
            "token": "tok",
            "payload": {
                "sessionId": "abc",
                "agent": "kimi",
                "source": "a-word-this-side-does-not-know",
                "reporter": "4021",
            },
        })
        .to_string();
        let Ok(Inbound::SessionBound { bound, .. }) = interpret(&content) else {
            panic!("expected a session binding");
        };
        assert_eq!(bound.agent, "kimi");
        assert_eq!(
            bound.source.as_deref(),
            Some("a-word-this-side-does-not-know")
        );
        assert_eq!(bound.reporter.as_deref(), Some("4021"));
    }

    // An empty string is what a shell reporter emits for a field it could not
    // fill, and it must read the same as omitting it — otherwise the webview
    // has to know which reporters interpolate blanks.
    #[test]
    fn an_empty_attribution_reads_as_unreported() {
        let content = serde_json::json!({
            "v": BRIDGE_PROTOCOL_VERSION,
            "type": "session.bound",
            "paneId": "pane-3",
            "token": "tok",
            "payload": {
                "sessionId": "abc",
                "agent": "claude",
                "source": "",
                "reporter": "",
            },
        })
        .to_string();
        let Ok(Inbound::SessionBound { bound, .. }) = interpret(&content) else {
            panic!("expected a session binding");
        };
        assert_eq!(bound.source, None);
        assert_eq!(bound.reporter, None);
    }

    // The opaque arm reads its reporter by the same rule: what the door lets
    // through as unnamed travels to the webview as unnamed.
    #[test]
    fn an_opaque_report_names_its_process_once_and_a_blank_one_names_none() {
        let named = interpret(&serde_json::json!({
            "v": BRIDGE_PROTOCOL_VERSION, "type": "agent.report", "paneId": "pane-3", "token": "tok",
            "payload": { "agent": "claude", "reporter": "4021" },
        }).to_string());
        let Ok(Inbound::Opaque { report, .. }) = named else { panic!("expected a report, got {named:?}") };
        assert_eq!(report.reporter.as_deref(), Some("4021"));
        for blank in [serde_json::json!(""), serde_json::json!(null)] {
            let content = serde_json::json!({
                "v": BRIDGE_PROTOCOL_VERSION, "type": "agent.report", "paneId": "pane-3", "token": "tok",
                "payload": { "agent": "claude", "reporter": blank },
            });
            let Ok(Inbound::Opaque { report, .. }) = interpret(&content.to_string()) else { panic!("expected a report") };
            assert_eq!(report.reporter, None, "{blank}");
        }
    }

    // A reporter that is there and is no name is not the same as one left
    // out: read as unnamed, it would be admitted from wherever an unnamed
    // sender is, and no strict check of a named process would ever run.
    #[test]
    fn a_reporter_that_is_not_a_name_makes_the_envelope_malformed() {
        for kind in ["agent.report", "session.bound"] {
            for odd in [serde_json::json!(4021), serde_json::json!(true), serde_json::json!({ "pid": 4021 }), serde_json::json!(["4021"])] {
                let content = serde_json::json!({
                    "v": BRIDGE_PROTOCOL_VERSION, "type": kind, "paneId": "pane-3", "token": "tok",
                    "payload": { "agent": "claude", "sessionId": "abc", "reporter": odd },
                });
                let read = interpret(&content.to_string());
                assert!(read.as_ref().is_err_and(|why| why.contains("reporter")), "{kind} {odd}: {read:?}");
            }
        }
    }

    // Same pin for the opaque wire shape (`src/ipc/bridgeReport.ts`): an
    // unnamed reporter is left out, never `null` — the webview reads only an
    // absent field as unnamed.
    #[test]
    fn agent_report_serializes_camel_case() {
        let json = serde_json::to_value(Report {
            pane_id: "pane-7".into(),
            reporter: None,
            payload: serde_json::json!({ "agent": "claude" }),
        })
        .unwrap();
        assert_eq!(
            json,
            serde_json::json!({
                "paneId": "pane-7", "payload": { "agent": "claude" },
            })
        );
        let named = serde_json::to_value(Report {
            pane_id: "pane-7".into(),
            reporter: Some("4021".into()),
            payload: serde_json::json!({ "agent": "claude", "reporter": "4021" }),
        })
        .unwrap();
        assert_eq!(
            named,
            serde_json::json!({
                "paneId": "pane-7", "reporter": "4021", "payload": { "agent": "claude", "reporter": "4021" },
            })
        );
    }

    #[test]
    fn log_strings_lose_control_characters() {
        assert_eq!(printable("a\x1b[31mb\nc"), "a[31mbc");
    }
}
