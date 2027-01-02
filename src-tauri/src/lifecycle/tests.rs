//! The machine as the app holds it — behind the journal folder's claim, in
//! managed state, behind the stores' gate — with doors that do what is asked.
//! The machine itself on its runtime, handler, journal and requester is the
//! crate's to test.

use super::testing::{booted, owners_until_idle_but, test_project_id, FakeDoors};
use keepdeck_fsm_runtime::request::Response;
use keepdeck_lifecycle::domain::ids::PaneId;
use keepdeck_lifecycle::domain::machine::snapshot::snapshot;
use keepdeck_lifecycle::domain::machine::Event;
use keepdeck_lifecycle::domain::model::{Answer, Consent, Intent};
use std::sync::Arc;
use std::time::Duration;

/// Owners answer every command, the deck saves, until the machine has
/// nothing left of its own.
async fn owners_until_idle(lifecycle: &super::Lifecycle) {
    owners_until_idle_but(lifecycle, &[]).await;
}

fn close_agent(pane: u64) -> Intent {
    Intent::CloseAgent { project: test_project_id(), pane: PaneId(pane), consent: Consent::default() }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_stores_gate_refuses_a_closed_panes_writes_and_no_one_elses() {
    use crate::forgotten::{Gate, Source};
    let dir = tempfile::tempdir().unwrap();
    let lifecycle = booted(dir.path(), Arc::new(FakeDoors)).await;
    let gate = Gate::new(super::MachineForgetting::new(lifecycle.requester()));
    let from = |pane: &str| Source { project: "ws-a".into(), team: Some("team-r".into()), pane: Some(pane.into()) };
    assert!(gate.admit(&from("pane-2")).is_ok(), "nothing is forgotten yet");

    let response = lifecycle.requester().request(|ask| Event::Intent { ask, intent: close_agent(2) }).await;
    assert!(matches!(response, Response::Replied(Answer::Accepted { .. })));
    owners_until_idle(&lifecycle).await;
    assert!(gate.admit(&from("pane-2")).is_err(), "the closed pane");
    assert!(gate.admit(&from("pane-1")).is_ok(), "its teammate");
    assert!(gate.admit(&Source::from("ws-a")).is_ok(), "its project");
}

/// The page is shown every command due but those of the owners the app
/// carries itself: no command has two carriers.
#[tokio::test(flavor = "multi_thread")]
async fn the_page_is_shown_no_command_of_an_owner_the_app_carries() {
    use keepdeck_lifecycle::domain::machine::snapshot::Heard;
    let dir = tempfile::tempdir().unwrap();
    let lifecycle = booted(dir.path(), Arc::new(FakeDoors)).await;
    let response = lifecycle.requester().request(|ask| Event::Intent { ask, intent: close_agent(2) }).await;
    assert!(matches!(response, Response::Replied(Answer::Accepted { .. })));
    let states = lifecycle.requester().machine().state();
    let due = snapshot(&states.borrow().value).commands;
    let carried = due.first().expect("a command due").owner;
    let mut shown = Vec::new();
    super::commands::publish(states, &[carried], |heard| {
        shown.push(heard);
        false
    })
    .await;
    let [Heard::Snapshot { versioned }] = &shown[..] else { panic!("one snapshot: {shown:?}") };
    let page: Vec<_> = versioned.snapshot.commands.iter().map(|due| due.id).collect();
    let others: Vec<_> = due.iter().filter(|due| due.owner != carried).map(|due| due.id).collect();
    assert!(!others.is_empty() && others.len() < due.len(), "commands of more owners than one: {due:?}");
    assert_eq!(page, others, "every other owner's command, and none of {carried:?}");
}

/// A second copy on a home the first one's machine runs on gets no machine
/// of its own: it is refused at the door, and the lock names the first.
#[tokio::test(flavor = "multi_thread")]
async fn a_second_copy_on_one_home_is_refused_and_names_the_first() {
    use keepdeck_lifecycle::domain::single::{Holder, Way};
    let dir = tempfile::tempdir().unwrap();
    let _first = booted(dir.path(), Arc::new(FakeDoors)).await;
    let first = Some(Holder { pid: std::process::id(), leaving: false });
    assert!(matches!(crate::single::enter(dir.path()), crate::single::Admission::Refused { holder, way: Way::Occupied } if holder == first));
}

/// The page hears each state as a snapshot, and when the machine's stream
/// ends, that the machine stopped.
#[tokio::test(flavor = "multi_thread")]
async fn the_page_hears_its_machine_stop() {
    use keepdeck_fsm_runtime::At;
    use keepdeck_lifecycle::domain::machine::snapshot::Heard;
    use keepdeck_lifecycle::domain::machine::State;
    let (publish, states) = tokio::sync::watch::channel(At { version: 0, value: State::start(Vec::new()) });
    let (to_page, mut page) = tokio::sync::mpsc::unbounded_channel();
    let send = move |message| to_page.send(message).is_ok();
    let publishing = tokio::spawn(super::commands::publish(states, &[], send));
    // A watch reader can skip an unseen state. Advance only after the page
    // has received the current snapshot, then collect everything through EOF.
    let fell = tokio::time::timeout(Duration::from_secs(2), async {
        let first = page.recv().await.expect("initial snapshot");
        publish.send_modify(|at| at.version = 1);
        let second = page.recv().await.expect("updated snapshot");
        drop(publish);
        publishing.await.unwrap();
        let mut messages = vec![first, second];
        while let Some(message) = page.recv().await {
            messages.push(message);
        }
        messages
    })
    .await
    .expect("the page receives both snapshots and the end of the stream");
    assert!(matches!(&fell[..], [Heard::Snapshot { versioned: first }, Heard::Snapshot { versioned: second }, Heard::Stopped] if first.version == 0 && second.version == 1), "{fell:?}");
}

/// The owners the app carries in Rust, written beside the lifecycle's
/// exported types: the page names the owners it carries by leaving these
/// out, so an owner that moves fails the page's compile where it is still
/// supplied. Written only when it changed, so the generated folder's drift
/// check covers it.
#[test]
fn the_carried_owners_are_written_beside_the_lifecycle_types() {
    let owners = super::CARRIED.iter().map(|owner| serde_json::to_string(owner).expect("an owner")).collect::<Vec<_>>().join(", ");
    let text = [
        "// Written by the app's test `the_carried_owners_are_written_beside_the_lifecycle_types`. Do not edit.".to_string(),
        "import type { Owner } from \"./Owner\";".to_string(),
        String::new(),
        "/** The owners whose commands the app carries in Rust: the page carries".to_string(),
        " * the rest, and is shown only those. */".to_string(),
        format!("export const CARRIED = [{owners}] as const satisfies readonly Owner[];"),
        String::new(),
    ]
    .join("\n");
    let dir = std::path::PathBuf::from(std::env::var("TS_RS_EXPORT_DIR").expect("set by .cargo/config.toml")).join("lifecycle");
    let file = dir.join("carried.ts");
    if std::fs::read_to_string(&file).ok().as_deref() != Some(text.as_str()) {
        std::fs::create_dir_all(&dir).expect("the folder");
        std::fs::write(&file, text).expect("written");
    }
}
