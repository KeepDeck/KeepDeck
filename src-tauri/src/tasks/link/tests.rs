//! The facts link on hand-driven lifecycle states: the machine's own rules
//! for them are its `queries::board_facts`, tested in its crate.

use std::time::Duration;

use keepdeck_lifecycle::domain::ids::TeamId;

use super::super::testing::booted;
use super::*;

fn teams(names: &[&str]) -> Option<BTreeSet<String>> {
    Some(names.iter().map(|name| name.to_string()).collect())
}

/// Waits for `facts` to change, and says what it is then.
async fn next(facts: &mut watch::Receiver<WorkspaceFacts>) -> WorkspaceFacts {
    tokio::time::timeout(Duration::from_secs(5), facts.changed()).await.expect("told").expect("still followed");
    facts.borrow_and_update().clone()
}

#[tokio::test]
async fn each_followed_workspace_hears_each_change_of_its_own_facts_and_of_no_other_s() {
    let (states, receiver) = watch::channel(At { version: 0, value: State::start(Vec::new()) });
    let workspaces = LifecycleWorkspaces::start(receiver);
    let mut a = workspaces.follow("ws-a");
    assert_eq!(*a.borrow(), WorkspaceFacts { teams: None, forgotten: false }, "before the handshake");

    let booted = booted();
    states.send_replace(At { version: 1, value: booted.clone() });
    assert_eq!(next(&mut a).await.teams, teams(&["team-1", "team-2"]));
    let b = workspaces.follow("ws-b");
    assert_eq!(b.borrow().teams, teams(&["team-x"]), "followed later, it starts on the facts now");

    let mut fewer = booted.clone();
    fewer.world.teams.remove(&TeamId("team-2".into()));
    states.send_replace(At { version: 2, value: fewer.clone() });
    assert_eq!(next(&mut a).await, WorkspaceFacts { teams: teams(&["team-1"]), forgotten: false });
    // Taken after the pass that told `ws-a`: the follower's lock.
    drop(workspaces.follow("ws-c"));
    assert!(!b.has_changed().unwrap(), "another workspace's change is not its own");

    let mut forgetting = fewer;
    forgetting.forgotten.workspaces.insert(WorkspaceId("ws-a".into()));
    states.send_replace(At { version: 3, value: forgetting });
    assert!(next(&mut a).await.forgotten);

    drop(states);
    let start = std::time::Instant::now();
    while Arc::strong_count(&workspaces) > 1 {
        assert!(start.elapsed() < Duration::from_secs(5), "the follower ends with the machine");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}
