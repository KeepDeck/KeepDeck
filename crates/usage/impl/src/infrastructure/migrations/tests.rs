use super::*;
use crate::domain::model::Place;
use rusqlite::Connection;
use std::collections::BTreeMap;

const DAY: f64 = 86_400_000.0;
const NOW: f64 = 400.0 * DAY;

fn place(pane: &str) -> Place {
    Place {
        workspace_id: "ws".into(),
        workspace_name: "Workspace".into(),
        workspace_cwd: "/w".into(),
        pane_id: pane.into(),
        pane_name: pane.into(),
        worktree: None,
        team: None,
    }
}

/// An empty store as a build of that schema made it.
fn store_of(schema: i64) -> Connection {
    let mut conn = Connection::open_in_memory().unwrap();
    let tx = conn.transaction().unwrap();
    migrate_to_1(&tx).unwrap();
    migrate_to_2(&tx, 1.0).unwrap();
    if schema == 3 {
        migrate_to_3(&tx, 1.0).unwrap();
    }
    tx.commit().unwrap();
    conn
}

fn carry_on(conn: &mut Connection, from: i64) {
    let tx = conn.transaction().unwrap();
    to_current(&tx, from, NOW).unwrap();
    tx.commit().unwrap();
}

/// By session and model: the tokens and the count.
fn buckets(conn: &Connection) -> BTreeMap<(i64, String), (TokenCounts, i64)> {
    let mut statement = conn.prepare("SELECT session, model, tokens, count FROM bucket").unwrap();
    let rows = statement.query_map([], |r| Ok(((r.get(0)?, r.get(1)?), (decoded(&r.get::<_, String>(2)?).unwrap(), r.get(3)?)))).unwrap();
    rows.map(|row| row.unwrap()).collect()
}

#[test]
fn a_schema_2_store_is_carried_into_schema_3_in_canonical_classes() {
    let mut conn = store_of(2);
    let place_json = encoded(&place("pane-1")).unwrap();
    conn.execute_batch(
        "INSERT INTO session (id, agent, session_id, observation) VALUES
             (1, 'claude', 'c1', '{}'), (2, 'codex', 'x1', '{}'), (3, 'claude', 'c2', '{}');",
    )
    .unwrap();
    let bucket = |session: i64, start: f64, model: &str, tokens: &str, pico: i64| {
        conn.execute(
            "INSERT INTO bucket (session, start, model, tokens, cost_pico, cost_events, count, calls, first_at, last_at, place)
             VALUES (?1, ?2, ?3, ?4, ?5, 1, 1, 1, ?2, ?2, ?6)",
            params![session, start, model, tokens, pico, place_json],
        )
        .unwrap();
    };
    bucket(1, DAY, "Opus 5.5 (1M context)", r#"{"input":10,"output":20,"cacheRead":300,"cacheWrite":40}"#, 5_000_000_000_000);
    bucket(1, DAY, "claude-opus-5-5", r#"{"input":1,"output":2}"#, 0);
    bucket(1, 2.0 * DAY, "", r#"{}"#, 7_000_000_000_000);
    bucket(2, DAY, "gpt-6.1-sol xhigh", r#"{"input":1000,"output":10,"cacheRead":900,"reasoning":4}"#, 0);
    conn.execute(
        "INSERT INTO event (event_id, session, occurred_at, captured_at, model, place, tokens, cost_usd, calls)
         VALUES ('usage-1', 3, ?1, ?1, 'Sonnet 5.5', ?2, '{\"input\":5,\"output\":6}', 0.5, 1)",
        params![NOW - 1000.0, place_json],
    )
    .unwrap();
    carry_on(&mut conn, 2);

    let first_seen: f64 = conn.query_row("SELECT first_seen FROM session WHERE id = 1", [], |r| r.get(0)).unwrap();
    assert_eq!(first_seen, NOW, "an old session is first seen by the call ledger at the migration");
    let buckets = buckets(&conn);
    let opus = &buckets[&(1, "anthropic/claude-opus-5-5".to_string())];
    assert_eq!((opus.0.input, opus.0.total, opus.1), (Some(11.0), Some(373.0), 2), "two spellings of one model in one bucket merge");
    assert_eq!(buckets[&(2, "openai/gpt-6.1-sol".to_string())].0.input, Some(100.0), "codex input loses its cached prefix");
    assert_eq!(buckets.len(), 2, "a price-only row is dropped");
    let event: (String, String) = conn.query_row("SELECT event_id, model FROM event", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    assert_eq!(event, ("usage-1".into(), "anthropic/claude-sonnet-5-5".into()));
}

#[test]
fn a_schema_3_store_rekeys_old_rows_under_the_key_their_model_is_booked_under() {
    let mut conn = store_of(3);
    conn
        .execute_batch(
            "INSERT INTO session (id, agent, session_id, first_seen) VALUES
                 (1, 'kimi', 'k1', 0), (2, 'opencode', 'o1', 0), (3, 'claude', 'c1', 0), (4, 'claude', 'c2', 0);",
        )
        .unwrap();
    let bucket_at = |session: i64, start: f64, model: &str, tokens: &str, first: f64, last: f64, pane: &str| {
        conn
            .execute(
                "INSERT INTO bucket (session, start, model, mode, tier, tokens, count, calls, first_at, last_at, place)
                 VALUES (?1, ?2, ?3, '', 0, ?4, 1, 1, ?5, ?6, ?7)",
                params![session, start, model, tokens, first, last, encoded(&place(pane)).unwrap()],
            )
            .unwrap();
    };
    let bucket = |session: i64, model: &str, tokens: &str, first: f64, last: f64, pane: &str| {
        bucket_at(session, DAY, model, tokens, first, last, pane);
    };
    bucket(1, "kimi/kimi-code/k3", r#"{"input":10,"output":1}"#, DAY + 10.0, DAY + 20.0, "pane-old");
    bucket(1, "kimi-code/k3", r#"{"input":5,"cacheRead":7}"#, DAY + 5.0, DAY + 30.0, "pane-new");
    bucket(1, "kimi/kimi-code/kimi-for-coding", r#"{"input":4}"#, DAY + 1.0, DAY + 2.0, "pane-old");
    bucket(2, "opencode/glm-5.3", r#"{"input":3}"#, DAY, DAY, "pane-1");
    // claude's first reports, before it named its model, then the model.
    bucket(3, "anthropic/", r#"{"cacheRead":100}"#, DAY + 1.0, DAY + 2.0, "pane-1");
    bucket(3, "anthropic/claude-fable-5-1", r#"{"cacheRead":50}"#, DAY + 3.0, DAY + 4.0, "pane-1");
    bucket_at(3, 2.0 * DAY, "anthropic/claude-opus-5-5", r#"{"cacheRead":20}"#, 2.0 * DAY, 2.0 * DAY, "pane-1");
    bucket_at(3, 3.0 * DAY, "anthropic/", r#"{"cacheRead":9}"#, 3.0 * DAY, 3.0 * DAY, "pane-1");
    // A counter's first sighting, booked as one figure: no call.
    bucket_at(3, 0.5 * DAY, "anthropic/", r#"{"cacheRead":5000000}"#, 0.5 * DAY, 0.5 * DAY, "pane-1");
    bucket(4, "anthropic/", r#"{"cacheRead":1}"#, DAY, DAY, "pane-2");
    conn
        .execute(
            "INSERT INTO event (event_id, session, occurred_at, captured_at, model, mode, tier, place, tokens, calls)
             VALUES ('e1', 1, ?1, ?1, 'kimi/kimi-code/kimi-for-coding', '', 0, ?2, '{\"input\":2}', 1)",
            params![NOW - 1000.0, encoded(&place("pane-old")).unwrap()],
        )
        .unwrap();
    carry_on(&mut conn, 3);
    let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
    assert_eq!(version, 4);
    let models: Vec<(i64, f64, String, String)> = conn
        .prepare("SELECT session, start, model, tokens FROM bucket ORDER BY session, start, model")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    let models: Vec<(i64, f64, &str, Option<f64>)> = models
        .iter()
        .map(|(session, start, model, tokens)| {
            (*session, *start / DAY, model.as_str(), decoded::<TokenCounts>(tokens).unwrap().cache_read)
        })
        .collect();
    assert_eq!(
        &models[..3],
        &[(1, 1.0, "kimi-code/k3", Some(7.0)), (1, 1.0, "kimi-code/kimi-for-coding", None), (2, 1.0, "opencode/glm-5.3", None)],
        "one key per kimi model; another agent's key stands"
    );
    assert_eq!(
        &models[3..],
        &[
            (3, 0.5, "anthropic/", Some(5_000_000.0)),
            (3, 1.0, "anthropic/claude-fable-5-1", Some(150.0)),
            (3, 2.0, "anthropic/claude-opus-5-5", Some(20.0)),
            (3, 3.0, "anthropic/claude-opus-5-5", Some(9.0)),
            (4, 1.0, "anthropic/", Some(1.0)),
        ],
        "an unnamed row takes its session's next named model, the last one after it, none in a session that named \
         none, and a lump bigger than any call stays unnamed"
    );
    let (tokens, counts, span, place): (String, (i64, i64), (f64, f64), String) = conn
        .query_row(
            "SELECT tokens, count, calls, first_at, last_at, place FROM bucket WHERE model = 'kimi-code/k3'",
            [],
            |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?), (r.get(3)?, r.get(4)?), r.get(5)?)),
        )
        .unwrap();
    let tokens: TokenCounts = decoded(&tokens).unwrap();
    assert_eq!((tokens.input, tokens.output, tokens.cache_read), (Some(15.0), Some(1.0), Some(7.0)));
    assert_eq!(counts, (2, 2), "the merged bucket counts both rows' events and calls");
    assert_eq!(span, (DAY + 5.0, DAY + 30.0), "its span covers both");
    assert_eq!(decoded::<Place>(&place).unwrap().pane_id, "pane-new", "it stays where the session was last");
    let event: String = conn.query_row("SELECT model FROM event WHERE event_id = 'e1'", [], |r| r.get(0)).unwrap();
    assert_eq!(event, "kimi-code/kimi-for-coding");
}
