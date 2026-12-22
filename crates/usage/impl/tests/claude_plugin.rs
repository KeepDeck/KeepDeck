//! What claude's plugin tells of a session is enough for the ledger to book it.
//! The plugin's own test holds it to the same calls
//! (`plugins/claude/src/usageTail.test.ts`).

mod support;

use keepdeck_usage::UsageCall;
use serde::Deserialize;
use support::files::*;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Session {
    /// Output tokens, hidden ones too.
    spent: f64,
    passed_on: Vec<PassedOn>,
}

#[derive(Deserialize)]
struct PassedOn {
    calls: Vec<UsageCall>,
}

#[tokio::test(start_paused = true)]
async fn a_killed_process_is_seen_though_the_next_one_waited_long_before_it_ended() {
    let session: Session = serde_json::from_str(include_str!("../../../../plugins/claude/conformance/killed.json")).unwrap();
    let rows: Vec<Vec<UsageCall>> = session.passed_on.into_iter().map(|row| row.calls).collect();
    for batches in [vec![rows.concat()], rows] {
        let files = Files::new();
        let app = files.ours().await;
        for (number, calls) in batches.into_iter().enumerate() {
            app.reported("s", TODAY + DAY + 10.0 * HOUR + number as f64, calls).await;
        }
        assert_eq!(files.booked("s"), session.spent);
    }
}
