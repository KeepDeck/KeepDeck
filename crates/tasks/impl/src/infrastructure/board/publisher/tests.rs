//! A board's life as the page hears it: its stage each time the page would
//! show another, each change withdrawn once, and the end last of all —
//! whatever states the publisher missed on the way.

use std::sync::Mutex;

use keepdeck_fsm_runtime::Runtime;

use super::*;
use crate::domain::log::LogAuthor;
use crate::domain::machine::{update, work, AskedAct, BoardRefusal, CommandId, Deleted, Event, Facts, Read, Refusal, Start};
use crate::infrastructure::board::hub::Channel;
use crate::infrastructure::base::testing::{base, Open};
use crate::infrastructure::board::handler::Handler;
use crate::infrastructure::board::port::StorePort;
use crate::infrastructure::board::{PendingCommands, PendingReplies};

/// Keeps what it is sent, in order.
#[derive(Default)]
struct Heard(Mutex<Vec<Published>>);

impl Channel for Heard {
    fn send(&self, message: Published) {
        self.0.lock().unwrap().push(message);
    }
}

impl Heard {
    fn all(&self) -> Vec<Published> {
        self.0.lock().unwrap().clone()
    }

    /// A hub `self` is the page of.
    fn hub(self: &Arc<Heard>) -> Arc<Hub> {
        let hub = Arc::new(Hub::default());
        hub.subscribe(self.clone());
        hub
    }
}

fn facts() -> Facts {
    Facts {
        store: Store::Ready,
        generation: 1,
        teams: Some(["team-1".into(), "team-2".into()].into()),
        leaving: Default::default(),
        forgotten: false,
        observed_at: 1_000,
    }
}

fn opened() -> State {
    State::start(Start::Open, "ws-1", 1, "run-1", facts())
}

/// `state` after `event`.
fn step(state: &State, event: Event) -> State {
    update(state, event).state.expect("the board moves on")
}

fn ready() -> State {
    step(&opened(), Event::Loaded { generation: 1, attempt: 0, read: Read::Nothing })
}

/// A ready board's life ended: its project forgotten, its rows deleted.
fn done() -> State {
    let forgetting = step(&ready(), Event::Forget { command: CommandId(1) });
    step(&forgetting, Event::Dropped { generation: 1, attempt: 0, result: Ok(Deleted::Cold) })
}

/// The change `id` withdrawn.
fn notice(id: u64) -> Notice {
    Notice { id, rev: id, tasks: vec![format!("task-{id}")], by: LogAuthor::Person, asked: AskedAct::Edit, refusal: Refusal::Board(BoardRefusal::UnknownTask { id: format!("task-{id}") }) }
}

fn with_notices(mut state: State, ids: &[u64]) -> State {
    state.notices = ids.iter().map(|&id| notice(id)).collect();
    state
}

fn at(version: u64, value: State) -> At<State> {
    At { version, value }
}

fn board(version: u64, stage: BoardStage) -> Published {
    Published::Board { project: "ws-1".into(), life: 1, version, stage }
}

fn withdrawn(ids: &[u64]) -> Published {
    Published::Withdrawn { project: "ws-1".into(), life: 1, notices: ids.iter().map(|&id| notice(id)).collect() }
}

const GONE: fn() -> Published = || Published::Gone { project: "ws-1".into(), life: 1 };

/// What `sent` sends of `state` at `version`.
fn next(sent: &mut Sent, version: u64, state: State) -> Vec<Published> {
    let seen = Seen::of(&at(version, state), sent.notice);
    sent.next(seen)
}

/// Each message as a line: what it is, and the versions it names.
fn lines(messages: &[Published]) -> Vec<String> {
    messages
        .iter()
        .map(|message| match message {
            Published::Board { version, stage, .. } => {
                let stage = match stage {
                    BoardStage::Loading => "loading",
                    BoardStage::Unreadable { .. } => "unreadable",
                    BoardStage::Ready { .. } => "ready",
                    BoardStage::Forgetting => "forgetting",
                };
                format!("board {version} {stage}")
            }
            Published::Delta(delta) => format!("delta {}-{}", delta.from, delta.to),
            Published::Withdrawn { notices, .. } => format!("withdrawn {:?}", notices.iter().map(|notice| notice.id).collect::<Vec<_>>()),
            Published::Gone { .. } => "gone".into(),
            Published::Store { store } => format!("store {store:?}"),
        })
        .collect()
}

/// Where a publisher says how far it has shown its life.
fn showing() -> Arc<watch::Sender<Showing>> {
    Arc::new(watch::Sender::new(Showing::Nothing))
}

/// Waits until `showing` says `now`.
async fn says(showing: &mut watch::Receiver<Showing>, now: Showing) {
    let said = tokio::time::timeout(std::time::Duration::from_secs(5), showing.wait_for(|showing| *showing == now)).await.is_ok_and(|said| said.is_ok());
    assert!(said, "never said {now:?}: {:?}", *showing.borrow());
}

/// A page that notes, as each message reaches it, how far the life was then
/// said shown.
struct Watching {
    showing: watch::Receiver<Showing>,
    heard: Mutex<Vec<(String, Showing)>>,
}

impl Channel for Watching {
    fn send(&self, message: Published) {
        let line = lines(&[message]).remove(0);
        self.heard.lock().unwrap().push((line, *self.showing.borrow()));
    }
}

impl Watching {
    fn of(showing: &watch::Sender<Showing>) -> Arc<Watching> {
        Arc::new(Watching { showing: showing.subscribe(), heard: Mutex::default() })
    }

    fn heard(&self) -> Vec<(String, Showing)> {
        self.heard.lock().unwrap().clone()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_life_is_said_shown_only_once_the_page_that_subscribed_was_handed_it() {
    let (states, receiver) = watch::channel(at(1, ready()));
    let shown = showing();
    let first = Watching::of(&shown);
    let hub = Arc::new(Hub::default());
    hub.subscribe(first.clone());
    let publishing = tokio::spawn(publish(receiver, Arc::clone(&hub), Arc::clone(&shown)));
    let mut showing = shown.subscribe();
    says(&mut showing, Showing::Upto { epoch: 1, version: 1 }).await;
    states.send_replace(at(2, made(&ready(), "first")));
    says(&mut showing, Showing::Upto { epoch: 1, version: 2 }).await;
    let second = Watching::of(&shown);
    hub.subscribe(second.clone());
    says(&mut showing, Showing::Upto { epoch: 2, version: 2 }).await;
    let shown_at = |epoch, version| Showing::Upto { epoch, version };
    assert_eq!(first.heard(), [("board 1 ready".to_string(), Showing::Nothing), ("delta 1-2".to_string(), shown_at(1, 1))]);
    assert_eq!(second.heard(), [("board 2 ready".to_string(), shown_at(1, 2))], "told the life over before it is said shown to it");
    drop(states);
    publishing.await.unwrap();
}

#[test]
fn a_life_settles_for_a_page_once_shown_to_it_at_a_version_or_once_its_publisher_broke() {
    let page = |epoch, version| Showing::Upto { epoch, version };
    assert!(!Showing::Nothing.settles(1, 1));
    assert!(page(1, 3).settles(1, 3) && page(1, 4).settles(1, 3) && page(2, 3).settles(1, 3));
    assert!(!page(1, 2).settles(1, 3), "an earlier state");
    assert!(!page(1, 3).settles(2, 3), "shown to a page before the one asking");
    assert!(Showing::Broke.settles(9, 9), "it will be shown nothing more");
}

/// On one thread: a page subscribing and a state coming while the publisher
/// waits are both there when it wakes.
#[tokio::test]
async fn a_page_subscribed_is_heeded_before_a_state_that_came_with_it() {
    for _ in 0..32 {
        let (states, receiver) = watch::channel(at(1, ready()));
        let first = Arc::new(Heard::default());
        let hub = first.hub();
        let publishing = tokio::spawn(publish(receiver, Arc::clone(&hub), showing()));
        heard_up_to(&first, 1).await;
        let second = Arc::new(Heard::default());
        states.send_replace(at(2, made(&ready(), "first")));
        hub.subscribe(second.clone());
        heard_up_to(&second, 1).await;
        assert_eq!(lines(&second.all()), ["board 2 ready"], "told the life over, not a change from a view it never had");
        drop(states);
        publishing.await.unwrap();
    }
}

/// The board's every state through four lives — each one the machine's own,
/// stepped by its own events — and what the page is told of each, as one
/// channel hears it: the page's feed is tested on these (task-1039).
struct Lives {
    /// Each life's states, in order: the version of each is its place.
    lives: Vec<Vec<State>>,
}

impl Lives {
    fn record() -> Lives {
        use crate::domain::change::TaskChange;
        use crate::domain::create::NewTask;
        use crate::domain::machine::{AskId, Intent, Op, WriteOutcome};
        use crate::domain::model::{Actor, TaskPriority, TaskStatus};
        let ask = |n: u64, op: Op| Intent { actor: Actor::User, closing: false, roster: vec![], op, guard: None, at: 1_000 + n as i64 * 10 }.asked(AskId(n));
        let change = |n: u64, id: &str, changes: Vec<TaskChange>| {
            let expected_parent = changes.iter().any(|change| matches!(change, TaskChange::Parent { .. })).then(String::new);
            ask(n, Op::Change { parent_assignment_v: None, old_parent_assignment_v: None, expected_blockers: None, id: id.into(), changes, expected_assignment_v: Some(0), expected_parent })
        };
        let create = |n: u64, title: &str, blocked_by: Option<Vec<String>>| {
            let task = NewTask { team_id: Some("team-1".into()), title: title.into(), blocked_by, ..NewTask::default() };
            ask(n, Op::Create { task, uid: format!("uid-{n}"), blocks: None })
        };
        // An intent taken, then its write landed: each a state of its own.
        let taken_and_saved = |states: &mut Vec<State>, event: Event, store_rev: i64| {
            let taken = step(states.last().expect("a state"), event);
            let Stage::Ready(held) = &taken.stage else { panic!("held: {:?}", taken.stage) };
            let flight = held.flight.as_ref().expect("its write in flight");
            let wrote = Event::Wrote { id: flight.id.clone(), attempt: flight.attempt, generation: flight.generation, outcome: WriteOutcome::Applied { store_rev } };
            let saved = step(&taken, wrote);
            states.extend([taken, saved]);
        };

        let mut first = vec![opened(), ready()];
        taken_and_saved(&mut first, create(1, "Write the brief", None), 1);
        taken_and_saved(&mut first, change(2, "task-1", vec![TaskChange::Comment { body: "On it.".into() }]), 2);
        taken_and_saved(&mut first, change(3, "task-1", vec![TaskChange::Title { to: "Write the whole brief".into() }, TaskChange::Body { to: "Two pages.".into() }]), 3);
        taken_and_saved(&mut first, create(4, "Review the brief", Some(vec!["task-1".into()])), 4);
        taken_and_saved(&mut first, change(5, "task-1", vec![TaskChange::AddLabel { label: "Docs".into() }]), 5);

        // The next life reads what the first wrote.
        let Stage::Ready(held) = &first.last().expect("a state").stage else { panic!("held") };
        let confirmed = &held.confirmed;
        let loaded = crate::domain::machine::LoadedBoard {
            board: confirmed.board.clone(),
            id: confirmed.id.clone(),
            store_rev: confirmed.store_rev,
            landings: confirmed.landings.clone(),
            receipt: confirmed.receipt.clone(),
        };
        let second_opened = State::start(Start::Open, "ws-1", 2, "run-1", facts());
        let second_ready = step(&second_opened, Event::Loaded { generation: 1, attempt: 0, read: Read::Board(Box::new(loaded)) });
        let mut second = vec![second_opened, second_ready];
        taken_and_saved(&mut second, change(1, "task-2", vec![TaskChange::Comment { body: "Waiting on the brief.".into() }]), 6);

        // A rename whose write's outcome is lost until its caller is told it
        // is not known to be saved; then refused with a conflict, the board
        // read back without the task, another's write having taken it away:
        // the rename is withdrawn, and the page told so.
        let flight_of = |state: &State| {
            let Stage::Ready(held) = &state.stage else { panic!("held: {:?}", state.stage) };
            held.flight.clone().expect("a write in flight")
        };
        let wrote = |flight: &crate::domain::machine::Flight, outcome| Event::Wrote { id: flight.id.clone(), attempt: flight.attempt, generation: flight.generation, outcome };
        let mut state = step(second.last().expect("a state"), change(2, "task-2", vec![TaskChange::Title { to: "Review both briefs".into() }]));
        second.push(state.clone());
        for _ in 0..crate::domain::machine::UNKNOWNS_TOLD {
            let flight = flight_of(&state);
            state = step(&state, wrote(&flight, WriteOutcome::Unknown));
            second.push(state.clone());
            state = step(&state, Event::Resend { id: flight.id, attempt: flight.attempt });
            second.push(state.clone());
        }
        state = step(&state, wrote(&flight_of(&state), WriteOutcome::Conflict));
        second.push(state.clone());
        let Stage::Ready(held) = &state.stage else { panic!("held: {:?}", state.stage) };
        let owed = held.reread.expect("the board read back");
        let first_task = std::sync::Arc::clone(held.confirmed.board.find("task-1").expect("the first task"));
        let theirs = crate::domain::machine::LoadedBoard {
            board: crate::domain::board::Board::new(3, vec![first_task], vec![]),
            id: held.confirmed.id.clone(),
            store_rev: 8,
            landings: held.confirmed.landings.clone(),
            receipt: Some("elsewhere".into()),
        };
        state = step(&state, Event::Reread { generation: owed.generation, attempt: owed.attempt, read: Read::Board(Box::new(theirs)) });
        assert_eq!(state.notices.len(), 1, "the rename withdrawn");
        second.push(state);

        // The second team closes. Its work stays on the project board.
        let theirs = NewTask { team_id: Some("team-2".into()), title: "Ship the site".into(), ..NewTask::default() };
        taken_and_saved(&mut second, ask(3, Op::Create { task: theirs, uid: "uid-site".into(), blocks: None }), 9);
        let teams = Some(std::collections::BTreeSet::from(["team-1".to_string()]));
        let released = Event::ProjectFacts { teams, leaving: Default::default(), observed_at: 1_035, forgotten: false };
        second.push(step(second.last().expect("a state"), released));

        // The first task copied; the write refused with a conflict, another's
        // write having taken the copy's key meanwhile. Decided again, the
        // copy gets the next key, and the first task's log line that named
        // the copy is written over: a tail that starts inside the history.
        let mut state = step(second.last().expect("a state"), ask(4, Op::Duplicate { expected_assignment_v: Some(0), id: "task-1".into(), uid: "uid-copy".into() }));
        second.push(state.clone());
        state = step(&state, wrote(&flight_of(&state), WriteOutcome::Conflict));
        second.push(state.clone());
        let Stage::Ready(held) = &state.stage else { panic!("held: {:?}", state.stage) };
        let owed = held.reread.expect("the board read back");
        let stored = &held.confirmed.board;
        let first_task = stored.find("task-1").expect("the first task");
        let another = crate::domain::model::Task {
            uid: "uid-another".into(),
            id: format!("task-{}", stored.next_id()),
            title: "Another's task".into(),
            log: vec![],
            comments: vec![],
            briefs: vec![],
            ..(**first_task).clone()
        };
        let mut tasks = stored.tasks().to_vec();
        tasks.push(std::sync::Arc::new(another));
        let theirs = crate::domain::machine::LoadedBoard {
            board: crate::domain::board::Board::new(stored.next_id() + 1, tasks, stored.relations().to_vec()),
            id: held.confirmed.id.clone(),
            store_rev: 10,
            landings: held.confirmed.landings.clone(),
            receipt: Some("elsewhere".into()),
        };
        state = step(&state, Event::Reread { generation: owed.generation, attempt: owed.attempt, read: Read::Board(Box::new(theirs)) });
        second.push(state.clone());
        let saved = step(&state, wrote(&flight_of(&state), WriteOutcome::Applied { store_rev: 11 }));
        second.push(saved);

        // A third life, reading what the second wrote: an epic made, the
        // first task put under it and walked to done, urgent work made under
        // it after, and a copy whose source another's write takes away — so
        // the views over an epic, its queue, closed work and a copy of
        // something gone have real lives to be tested on.
        let Stage::Ready(held) = &second.last().expect("a state").stage else { panic!("held at the second life's end") };
        let confirmed = &held.confirmed;
        let loaded = crate::domain::machine::LoadedBoard {
            board: confirmed.board.clone(),
            id: confirmed.id.clone(),
            store_rev: confirmed.store_rev,
            landings: confirmed.landings.clone(),
            receipt: confirmed.receipt.clone(),
        };
        let third_opened = State::start(Start::Open, "ws-1", 3, "run-1", facts());
        let third_ready = step(&third_opened, Event::Loaded { generation: 1, attempt: 0, read: Read::Board(Box::new(loaded)) });
        let mut third = vec![third_opened, third_ready];
        let epic = NewTask { team_id: Some("team-1".into()), title: "Ship the docs".into(), kind: Some("epic".into()), ..NewTask::default() };
        taken_and_saved(&mut third, ask(1, Op::Create { task: epic, uid: "uid-epic".into(), blocks: None }), 12);
        let Stage::Ready(held) = &third.last().expect("a state").stage else { panic!("held") };
        let epic_key = held.data.by_uid("uid-epic").expect("the epic made").id.clone();
        taken_and_saved(&mut third, change(2, "task-1", vec![TaskChange::Parent { to: Some(epic_key.clone()) }]), 13);
        for (n, to) in [(3, TaskStatus::InProgress), (4, TaskStatus::Review), (5, TaskStatus::Done)] {
            taken_and_saved(&mut third, change(n, "task-1", vec![TaskChange::Status { to }]), 11 + n as i64);
        }

        // Urgent work made under the epic: last on the board, first in the
        // queue.
        let urgent = NewTask {
            team_id: Some("team-1".into()),
            title: "Fix the index".into(),
            priority: Some(TaskPriority::High),
            parent: Some(epic_key),
            ..NewTask::default()
        };
        taken_and_saved(&mut third, ask(6, Op::Create { task: urgent, uid: "uid-urgent".into(), blocks: None }), 17);

        // A copy whose source leaves the board: commented on, its write
        // refused with a conflict, the board read back without the source,
        // another's write having taken it away.
        taken_and_saved(&mut third, ask(7, Op::Duplicate { expected_assignment_v: Some(0), id: "task-5".into(), uid: "uid-copy-2".into() }), 18);
        let Stage::Ready(held) = &third.last().expect("a state").stage else { panic!("held") };
        let copy_key = held.data.by_uid("uid-copy-2").expect("the copy made").id.clone();
        let mut state = step(third.last().expect("a state"), change(8, &copy_key, vec![TaskChange::Comment { body: "Its source went.".into() }]));
        third.push(state.clone());
        state = step(&state, wrote(&flight_of(&state), WriteOutcome::Conflict));
        third.push(state.clone());
        let Stage::Ready(held) = &state.stage else { panic!("held: {:?}", state.stage) };
        let owed = held.reread.expect("the board read back");
        let stored = &held.confirmed.board;
        let without_source: Vec<_> = stored.tasks().iter().filter(|task| task.id != "task-5").cloned().collect();
        let theirs = crate::domain::machine::LoadedBoard {
            board: crate::domain::board::Board::new(stored.next_id(), without_source, stored.relations().to_vec()),
            id: held.confirmed.id.clone(),
            store_rev: 19,
            landings: held.confirmed.landings.clone(),
            receipt: Some("elsewhere".into()),
        };
        state = step(&state, Event::Reread { generation: owed.generation, attempt: owed.attempt, read: Read::Board(Box::new(theirs)) });
        third.push(state.clone());
        let saved = step(&state, wrote(&flight_of(&state), WriteOutcome::Applied { store_rev: 20 }));
        third.push(saved);

        // A fourth life, on a board of its own making: the shapes the views
        // lay out that the first three never reach — work parked, blocked
        // and cancelled; a task waiting on two, one of them let go; work held
        // by a role under an epic; a second epic, closed with its work; a
        // second team's labels, as many as a task may carry; artifacts
        // attached; a holder the page's roster does not name; and blocked
        // work held by a role.
        let fourth_opened = State::start(Start::Open, "ws-1", 4, "run-1", facts());
        let fourth_ready = step(&fourth_opened, Event::Loaded { generation: 1, attempt: 0, read: Read::Nothing });
        let mut fourth = vec![fourth_opened, fourth_ready];
        let asked = |n: u64, op: Op| {
            let roster = vec!["lead".to_string(), "impl-1".to_string(), "tester-1".to_string()];
            Intent { actor: Actor::User, closing: false, roster, op, guard: None, at: 2_000 + n as i64 * 10 }.asked(AskId(n))
        };
        let on_team_1 = |title: &str| NewTask { team_id: Some("team-1".into()), title: title.into(), ..NewTask::default() };
        let made = [
            ("uid-plan", NewTask { kind: Some("epic".into()), ..on_team_1("Plan the release") }),
            ("uid-notes", NewTask { parent: Some("task-1".into()), assignee: Some("impl-1".into()), labels: Some(vec!["docs".into()]), ..on_team_1("Draft the notes") }),
            ("uid-links", on_team_1("Check the links")),
            (
                "uid-publish",
                NewTask { blocked_by: Some(vec!["task-2".into(), "task-3".into()]), assignee: Some("impl-1".into()), ..on_team_1("Publish the notes") },
            ),
            (
                "uid-next",
                NewTask {
                    status: Some("backlog".into()),
                    assignee: Some("tester-1".into()),
                    artifacts: Some(vec!["kd-tasks".into(), "gone".into()]),
                    ..on_team_1("Sketch what comes next")
                },
            ),
            (
                "uid-translate",
                NewTask {
                    team_id: Some("team-2".into()),
                    labels: Some(["i18n", "fr", "de", "es", "it"].map(String::from).to_vec()),
                    ..on_team_1("Translate the docs")
                },
            ),
            ("uid-retire", NewTask { kind: Some("epic".into()), labels: Some(vec!["site".into()]), ..on_team_1("Retire the old site") }),
            ("uid-archive", NewTask { parent: Some("task-7".into()), assignee: Some("impl-1".into()), ..on_team_1("Archive the pages") }),
            // Urgent work under the first epic, made last: first in the queue.
            ("uid-date", NewTask { parent: Some("task-1".into()), priority: Some(TaskPriority::High), ..on_team_1("Fix the release date") }),
        ];
        let mut n = 0;
        let mut rev = 20;
        for (uid, task) in made {
            (n, rev) = (n + 1, rev + 1);
            taken_and_saved(&mut fourth, asked(n, Op::Create { task, uid: uid.into(), blocks: None }), rev);
        }
        // The second epic closed with its work; one of the tasks task-4 waits
        // on let go; task-4 itself blocked, its work held by its role.
        let moved = [("task-8", TaskStatus::Done), ("task-7", TaskStatus::Done), ("task-3", TaskStatus::Cancelled), ("task-4", TaskStatus::Blocked)];
        for (id, to) in moved {
            (n, rev) = (n + 1, rev + 1);
            taken_and_saved(&mut fourth, asked(n, Op::Change { parent_assignment_v: None, old_parent_assignment_v: None, expected_blockers: None, id: id.into(), changes: vec![TaskChange::Status { to }], expected_assignment_v: Some(0), expected_parent: None }), rev);
        }
        Lives { lives: vec![first, second, third, fourth] }
    }

    /// What one channel hears of every life: each state as the publisher
    /// sends it, and each life's end.
    fn heard(&self) -> Vec<Published> {
        let mut heard = Vec::new();
        for states in &self.lives {
            let mut sent = Sent::of(&states[0]);
            for (version, state) in states.iter().enumerate() {
                heard.extend(next(&mut sent, version as u64, state.clone()));
            }
            heard.push(Published::Gone { project: states[0].project.clone(), life: states[0].life });
        }
        heard
    }

    /// What a page subscribing at each state of a life would be shown first:
    /// the board as it stands then — none once the life is over.
    fn fresh(&self) -> Vec<serde_json::Value> {
        let mut fresh = Vec::new();
        for states in &self.lives {
            for (version, state) in states.iter().enumerate() {
                if let Some(board @ Published::Board { .. }) = next(&mut Sent::of(state), version as u64, state.clone()).into_iter().next() {
                    fresh.push(serde_json::json!({ "life": state.life, "version": version, "board": board }));
                }
            }
        }
        fresh
    }

    /// Each task's details as the page reads them at each state that holds
    /// the board.
    fn details(&self) -> Vec<serde_json::Value> {
        let mut details = Vec::new();
        for states in &self.lives {
            for (version, state) in states.iter().enumerate() {
                let Ok(held) = state.met(false) else { continue };
                for task in held.data.tasks() {
                    let task = crate::domain::read::TaskDetails::of(&held.data, task);
                    details.push(serde_json::json!({ "life": state.life, "version": version, "task": task }));
                }
            }
        }
        details
    }
}

/// The board's real lives, written beside the exported types for the page's
/// feed to be tested on — written only when they changed, so the generated
/// folder's drift check covers them.
#[test]
fn the_feed_s_examples_are_written_beside_the_exported_types() {
    let lives = Lives::record();
    let heard = lives.heard();
    assert!(matches!(heard.last(), Some(Published::Gone { life: 4, .. })), "each life ends with its Gone");
    // One entry a line: the file stays small, and a change to one state is
    // a change to its own lines.
    let typed = |name: &str, doc: &str, ty: &str, entries: Vec<serde_json::Value>| {
        let lines: Vec<String> = entries.iter().map(|entry| format!("  {}", serde_json::to_string(entry).expect("json"))).collect();
        format!("/** {doc} */\nexport const {name}: {ty} = [\n{}\n];\n", lines.join(",\n"))
    };
    let text = [
        "// Written by the tasks crate's test `the_feed_s_examples_are_written_beside_the_exported_types`. Do not edit.\n".to_string(),
        "import type { Published } from \"./Published\";\nimport type { TaskDetails } from \"./TaskDetails\";\n".to_string(),
        typed(
            "heard",
            "What one channel heard of four lives of one board: every state of each, as its publisher sent it.",
            "Published[]",
            heard.iter().map(|message| serde_json::json!(message)).collect(),
        ),
        typed("fresh", "What a page subscribing at each state would be shown first: the board whole.", "{ life: number; version: number; board: Published }[]", lives.fresh()),
        typed(
            "details",
            "Each task's details as the page reads them at each state that holds the board.",
            "{ life: number; version: number; task: TaskDetails }[]",
            lives.details(),
        ),
    ]
    .join("\n");
    let dir = std::path::PathBuf::from(std::env::var("TS_RS_EXPORT_DIR").expect("set by .cargo/config.toml")).join("tasks");
    let file = dir.join("feedExamples.ts");
    if std::fs::read_to_string(&file).ok().as_deref() != Some(text.as_str()) {
        std::fs::create_dir_all(&dir).expect("the folder");
        std::fs::write(&file, text).expect("written");
    }
}

/// Waits until `heard` holds `count` messages.
async fn heard_up_to(heard: &Heard, count: usize) {
    let start = std::time::Instant::now();
    while heard.all().len() < count {
        assert!(start.elapsed() < std::time::Duration::from_secs(5), "{:?}", lines(&heard.all()));
        tokio::task::yield_now().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_page_that_subscribes_is_told_the_life_all_over_and_carried_on_from_there() {
    let (states, receiver) = watch::channel(at(1, ready()));
    let first = Arc::new(Heard::default());
    let hub = first.hub();
    let publishing = tokio::spawn(publish(receiver, Arc::clone(&hub), showing()));
    heard_up_to(&first, 1).await;
    states.send_replace(at(2, made(&ready(), "first")));
    heard_up_to(&first, 2).await;
    let second = Arc::new(Heard::default());
    hub.subscribe(second.clone());
    heard_up_to(&second, 1).await;
    let restarted = second.all();
    let Some(Published::Board { version: 2, stage: BoardStage::Ready { board }, .. }) = restarted.first() else { panic!("{:?}", lines(&restarted)) };
    assert_eq!(board.tasks.len(), 1, "the board whole, as it stands");
    states.send_replace(at(3, made(&made(&ready(), "first"), "second")));
    heard_up_to(&second, 2).await;
    assert_eq!(lines(&second.all()), ["board 2 ready", "delta 2-3"], "carried on from the view it was given");
    assert_eq!(lines(&first.all()), ["board 1 ready", "delta 1-2"], "the old page hears no more");
    drop(states);
    publishing.await.unwrap();
}

/// On one thread with time stopped: the clock moves only once every task is
/// idle, so a pause after a change comes after the publisher has dealt with
/// it — what it did not send, it will not.
#[tokio::test(start_paused = true)]
async fn the_store_is_told_at_once_at_each_change_of_it_and_all_over_to_a_new_page() {
    let (facts, receiver) = watch::channel(BaseFacts { store: Store::Pending, generation: 1 });
    let first = Arc::new(Heard::default());
    let hub = first.hub();
    let publishing = tokio::spawn(publish_store(receiver, Arc::clone(&hub)));
    heard_up_to(&first, 1).await;
    facts.send_replace(BaseFacts { store: Store::Pending, generation: 2 });
    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    assert_eq!(first.all().len(), 1, "a new file is no change of the store's code");
    facts.send_replace(BaseFacts { store: Store::Ready, generation: 2 });
    heard_up_to(&first, 2).await;
    assert_eq!(lines(&first.all()), ["store Pending", "store Ready"], "what is no store's code is not told");
    let second = Arc::new(Heard::default());
    hub.subscribe(second.clone());
    heard_up_to(&second, 1).await;
    assert_eq!(lines(&second.all()), ["store Ready"]);
    let json = serde_json::to_value(Published::Store { store: Store::TooNew }).unwrap();
    assert_eq!(json, serde_json::json!({ "kind": "store", "store": { "kind": "too-new" } }));
    drop(facts);
    publishing.await.unwrap();
}

/// `state` with a task made by the person.
fn made(state: &State, title: &str) -> State {
    let task = crate::domain::create::NewTask { team_id: Some("team-1".into()), title: title.into(), ..Default::default() };
    let op = crate::domain::machine::Op::Create { task, uid: format!("uid-{title}"), blocks: None };
    let intent = crate::domain::machine::Intent { actor: crate::domain::model::Actor::User, closing: false, roster: vec![], op, guard: None, at: 5 };
    step(state, intent.asked(crate::domain::machine::AskId(1)))
}

#[test]
fn a_board_is_shown_anew_each_time_the_page_would_show_another_stage_and_only_then() {
    let mut sent = Sent::of(&opened());
    assert_eq!(lines(&next(&mut sent, 0, opened())), ["board 0 loading"]);
    let failed = Read::Unreadable(LoadFault::Failed { cause: crate::domain::machine::ReadFailure::Busy });
    let unreadable = step(&opened(), Event::Loaded { generation: 1, attempt: 0, read: failed });
    assert_eq!(lines(&next(&mut sent, 1, unreadable.clone())), ["board 1 unreadable"]);
    let reading = step(&unreadable, Event::LoadDue { attempt: 0 });
    assert_ne!(reading.stage, unreadable.stage);
    assert!(next(&mut sent, 2, reading).is_empty(), "read again: the page shows the same");
    assert_eq!(lines(&next(&mut sent, 3, ready())), ["board 3 ready"]);
    assert!(next(&mut sent, 4, ready()).is_empty(), "the same board");
    let forgetting = step(&ready(), Event::Forget { command: CommandId(1) });
    assert_eq!(lines(&next(&mut sent, 6, forgetting)), ["board 6 forgetting"]);
    assert!(next(&mut sent, 7, done()).is_empty(), "a life over is shown no more");
}

#[test]
fn a_held_board_is_carried_on_from_the_version_the_page_holds() {
    let mut sent = Sent::of(&opened());
    next(&mut sent, 1, ready());
    let one = made(&ready(), "first");
    let sent_one = next(&mut sent, 2, one.clone());
    let Some(Published::Delta(delta)) = sent_one.first() else { panic!("a delta: {sent_one:?}") };
    assert_eq!((delta.from, delta.to, delta.rev), (1, 2, 1));
    assert_eq!(delta.changes.born.iter().map(|view| view.head.title.as_str()).collect::<Vec<_>>(), ["first"]);
    assert!(matches!(delta.changes.saving, Some(Saving::Owed { .. })), "taken, not yet written");
    assert!(next(&mut sent, 3, one.clone()).is_empty(), "nothing new: nothing sent");
    let two = made(&one, "second");
    assert_eq!(lines(&next(&mut sent, 5, two)), ["delta 2-5"], "from the version the page holds, the states between skipped");
}

#[test]
fn each_change_withdrawn_is_told_once() {
    let mut sent = Sent::of(&opened());
    next(&mut sent, 1, ready());
    assert_eq!(next(&mut sent, 3, with_notices(ready(), &[1])), [withdrawn(&[1])]);
    assert!(next(&mut sent, 4, with_notices(ready(), &[1])).is_empty(), "told already");
    let changed = with_notices(made(&ready(), "first"), &[1, 2, 3]);
    assert_eq!(lines(&next(&mut sent, 6, changed)), ["delta 1-6", "withdrawn [2, 3]"]);
}

#[test]
fn what_is_published_reads_on_the_page_as_its_generated_types_say() {
    let json = |message: Published| serde_json::to_value(message).unwrap();
    assert_eq!(json(board(3, BoardStage::Loading)), serde_json::json!({ "kind": "board", "project": "ws-1", "life": 1, "version": 3, "stage": { "kind": "loading" } }));
    let fault = BoardStage::Unreadable { fault: LoadFault::Inconsistent { detail: "rows".into() } };
    assert_eq!(json(board(3, fault))["stage"], serde_json::json!({ "kind": "unreadable", "fault": { "kind": "inconsistent", "detail": "rows" } }));
    let mut sent = Sent::of(&opened());
    let ready = json(next(&mut sent, 1, ready()).remove(0));
    assert_eq!((ready["stage"]["kind"].clone(), ready["stage"]["board"]["rev"].clone()), (serde_json::json!("ready"), serde_json::json!(0)));
    let delta = json(next(&mut sent, 2, made(&self::ready(), "first")).remove(0));
    let fields: Vec<&str> = delta.as_object().unwrap().keys().map(String::as_str).collect();
    let mut expected = ["kind", "project", "life", "from", "to", "rev", "changed", "born", "removed", "teams", "teamsGone", "log", "details", "news", "queue", "saving"];
    expected.sort_unstable();
    assert_eq!(fields, expected, "the delta's own fields and its changes, side by side");
    assert_eq!(delta["kind"], serde_json::json!("delta"));
    let notice = serde_json::json!({ "id": 1, "rev": 1, "tasks": ["task-1"], "by": { "kind": "person" }, "asked": { "kind": "edit" }, "refusal": { "kind": "unknown-task", "id": "task-1" } });
    assert_eq!(json(withdrawn(&[1])), serde_json::json!({ "kind": "withdrawn", "project": "ws-1", "life": 1, "notices": [notice] }));
    assert_eq!(json(GONE()), serde_json::json!({ "kind": "gone", "project": "ws-1", "life": 1 }));
}

#[tokio::test]
async fn a_life_seen_only_at_its_end_tells_its_changes_withdrawn_and_then_that_it_is_gone() {
    let (states, receiver) = watch::channel(at(1, ready()));
    states.send_replace(at(4, with_notices(done(), &[1])));
    let heard = Arc::new(Heard::default());
    publish(receiver, heard.hub(), showing()).await;
    assert_eq!(heard.all(), [withdrawn(&[1]), GONE()], "no board to show, and the change withdrawn told all the same");
    drop(states);
}

#[tokio::test]
async fn a_life_whose_machine_is_gone_without_its_end_is_gone_all_the_same() {
    let (states, receiver) = watch::channel(at(1, ready()));
    let heard = Arc::new(Heard::default());
    let publishing = tokio::spawn(publish(receiver, heard.hub(), showing()));
    tokio::task::yield_now().await;
    states.send_replace(at(2, with_notices(ready(), &[1])));
    drop(states);
    publishing.await.unwrap();
    let all = heard.all();
    assert_eq!(all.last(), Some(&GONE()));
    assert!(all.contains(&withdrawn(&[1])), "its last state told before it: {all:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_running_board_is_published_until_its_life_ends_and_gone_is_the_last_word() {
    let (_dir, base, _) = base();
    base.enable().unwrap();
    let facts = Facts { generation: base.generation(), ..facts() };
    let replies = PendingReplies::default();
    let port = Arc::new(StorePort::new(&base, base.lease().ok(), Arc::new(Open)));
    let handler = Handler::new("ws-1", port, replies.clone(), PendingCommands::default());
    let machine = Runtime::start(State::start(Start::Open, "ws-1", 1, "run-1", facts), update, work, handler);
    let heard = Arc::new(Heard::default());
    let publishing = tokio::spawn(publish(machine.state(), heard.hub(), showing()));
    let mut states = machine.state();
    states.wait_for(|at| matches!(at.value.stage, Stage::Ready(_))).await.unwrap();
    machine.send(Event::Forget { command: CommandId(1) });
    publishing.await.unwrap();
    assert!(matches!(machine.state().borrow().value.stage, Stage::Done { .. }), "its life over, and the machine still held");
    let all = heard.all();
    assert_eq!(all.last(), Some(&GONE()));
    let versions: Vec<u64> = all
        .iter()
        .filter_map(|message| match message {
            Published::Board { version, .. } => Some(*version),
            _ => None,
        })
        .collect();
    assert!(versions.windows(2).all(|pair| pair[0] < pair[1]), "in the order the board moved: {all:?}");
}
