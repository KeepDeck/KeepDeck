//! Keep a PTY waiting so the host test can exercise early service calls.
use super::{Registration, SessionId, SpawnSpec};
use std::sync::Weak;
use std::time::Duration;

pub(super) fn take_delay(spec: &mut SpawnSpec) -> bool {
    spec.env
        .iter()
        .position(|(key, _)| key == "KD_TEST_DELAY_ACTIVATION")
        .is_some_and(|i| spec.env.remove(i).1 == "1")
}

pub(super) fn defer(activation: Weak<Registration>, id: SessionId) {
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(6)).await;
        if let Some(client) = activation.upgrade() {
            client.activate(id);
        }
    });
}
