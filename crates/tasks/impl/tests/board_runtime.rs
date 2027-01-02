//! A board's machine at work on the runtime, under paused time, against a
//! fake store (§11 "Время"): when an answer comes, what is sent again and
//! after how long, and that every call to the store comes back as an event —
//! a panic included. The rules themselves are tested on plain `update` and
//! `work`; here, their timing and the handler's wiring.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use keepdeck_fsm_runtime::request::{self, Response};
use keepdeck_fsm_runtime::Runtime;
use keepdeck_tasks::domain::board::Board;
use keepdeck_tasks::domain::change::TaskChange;
use keepdeck_tasks::domain::machine::*;
use keepdeck_tasks::domain::model::{Actor, Task, TaskKind, TaskPriority, TaskStatus};
use keepdeck_tasks::infrastructure::board::handler::Handler;
use keepdeck_tasks::infrastructure::board::hub::{Channel, Hub};
use keepdeck_tasks::infrastructure::board::publisher::{publish, Published, Showing};
use keepdeck_tasks::infrastructure::board::{PendingCommands, PendingReplies, Requester};
use tokio::sync::mpsc;
use tokio::time::Instant;

const SECOND: Duration = Duration::from_secs(1);

/// What the board asked of its store, in order.
#[derive(Clone, Debug, PartialEq)]
enum Call {
    Load(u64),
    Write(BoardWrite),
    Delete(u64),
    Generation,
}

/// A store that answers as it is told, in order, and says what it was asked.
/// Unscripted, it reads nothing, takes every write, deletes live, and its
/// file is the first.
struct Fake {
    calls: mpsc::UnboundedSender<Call>,
    /// `None` panics.
    loads: Mutex<VecDeque<Option<Read>>>,
    /// `None` panics.
    writes: Mutex<VecDeque<Option<WriteOutcome>>>,
    deletes: Mutex<VecDeque<Result<Deleted, DropFault>>>,
    /// When set, the next delete waits for its word before it answers.
    delete_gate: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
    generations: Mutex<VecDeque<u64>>,
}

impl Fake {
    fn new() -> (Arc<Fake>, mpsc::UnboundedReceiver<Call>) {
        let (calls, heard) = mpsc::unbounded_channel();
        let fake = Fake {
            calls,
            loads: Mutex::default(),
            writes: Mutex::default(),
            deletes: Mutex::default(),
            delete_gate: Mutex::default(),
            generations: Mutex::default(),
        };
        (Arc::new(fake), heard)
    }

    fn loads(&self, reads: impl IntoIterator<Item = Option<Read>>) {
        self.loads.lock().unwrap().extend(reads);
    }

    fn writes(&self, outcomes: impl IntoIterator<Item = WriteOutcome>) {
        self.writes.lock().unwrap().extend(outcomes.into_iter().map(Some));
    }
}

impl BoardStore for Fake {
    fn load(&self, _: &str, generation: u64) -> Read {
        let _ = self.calls.send(Call::Load(generation));
        // Let go of the script before a panic, so the next read is answered.
        let next = self.loads.lock().unwrap().pop_front();
        match next {
            Some(Some(read)) => read,
            Some(None) => panic!("the store's read panicked"),
            None => Read::Nothing,
        }
    }

    fn write(&self, _: &str, write: &BoardWrite) -> WriteOutcome {
        let _ = self.calls.send(Call::Write(write.clone()));
        let next = self.writes.lock().unwrap().pop_front();
        match next {
            Some(Some(outcome)) => outcome,
            Some(None) => panic!("the store's write panicked"),
            None => WriteOutcome::Applied { store_rev: 1 },
        }
    }

    fn delete(&self, _: &str, generation: u64) -> Result<Deleted, DropFault> {
        let _ = self.calls.send(Call::Delete(generation));
        let gate = self.delete_gate.lock().unwrap().take();
        if let Some(gate) = gate {
            let _ = gate.recv();
        }
        self.deletes.lock().unwrap().pop_front().unwrap_or(Ok(Deleted::Live))
    }

    fn generation(&self) -> u64 {
        let _ = self.calls.send(Call::Generation);
        self.generations.lock().unwrap().pop_front().unwrap_or(1)
    }
}

/// The lifecycle's forget commands, asked of a running board.
type Commands = request::Requester<State, Event, CommandId, Forgot>;

/// A board of `ws-1` started for `start` on the store `fake`, its file the
/// first and writable.
fn started(fake: Arc<Fake>, start: Start) -> (Requester, Commands) {
    let (replies, commands) = (PendingReplies::default(), PendingCommands::default());
    let facts = Facts { store: Store::Ready, generation: 1, teams: Some(["team-1".into()].into()), leaving: Default::default(), observed_at: 4_000, forgotten: false };
    let handler = Handler::new("ws-1", fake, replies.clone(), commands.clone());
    let machine = Runtime::start(State::start(start, "ws-1", 1, "run-1", facts), update, work, handler);
    (Requester::new(machine.clone(), replies, AskId), Commands::new(machine, commands, CommandId))
}

fn task(id: &str) -> Task {
    Task {
        uid: format!("uid-{id}"),
        id: id.into(),
        team_id: Some("team-1".into()),
        assignment_v: 0,
        author_team_id: None,
        kind: TaskKind::Task,
        title: format!("Task {id}"),
        body: String::new(),
        body_v: 1,
        briefs: Vec::new(),
        status: TaskStatus::Todo,
        priority: TaskPriority::Normal,
        assignee: None,
        author: "lead".into(),
        artifacts: Vec::new(),
        labels: Vec::new(),
        comments: Vec::new(),
        log: Vec::new(),
        created: 1_000,
        updated: 1_000,
    }
}

/// The store's board `b-1` at revision 7 holding `task-1`, its receipt `receipt`.
fn stored(receipt: &str, task: Task) -> Read {
    let board = Board::new(2, vec![Arc::new(task)], Vec::new());
    Read::Board(Box::new(LoadedBoard { board, id: Some("b-1".into()), store_rev: 7, landings: Default::default(), receipt: Some(receipt.into()) }))
}

/// A board read whole and ready, `task-1` on it.
async fn ready() -> (Arc<Fake>, mpsc::UnboundedReceiver<Call>, Requester, Commands) {
    let (fake, mut heard) = Fake::new();
    fake.loads([Some(stored("req-0", task("task-1")))]);
    let (board, commands) = started(Arc::clone(&fake), Start::Open);
    assert_eq!(heard.recv().await, Some(Call::Load(1)));
    let mut states = board.machine().state();
    states.wait_for(|at| matches!(at.value.stage, Stage::Ready(_))).await.expect("the board");
    (fake, heard, board, commands)
}

fn ask_comment(board: &Requester, body: &str) -> tokio::task::JoinHandle<Response<Answer>> {
    let board = board.clone();
    let body = body.to_string();
    tokio::spawn(async move {
        board
            .request(|ask| {
                let op = Op::Change { parent_assignment_v: None, old_parent_assignment_v: None, expected_blockers: None, expected_assignment_v: Some(0), expected_parent: None, id: "task-1".into(), changes: vec![TaskChange::Comment { body }] };
                Intent { actor: Actor::User, closing: false, roster: Vec::new(), op, guard: None, at: 5_000 }.asked(ask)
            })
            .await
    })
}

fn saved(response: Response<Answer>) -> Option<NotSaved> {
    match response {
        Response::Replied(Answer::Applied { unsaved, .. }) => unsaved,
        other => panic!("not applied: {other:?}"),
    }
}

fn written(call: Option<Call>) -> BoardWrite {
    match call {
        Some(Call::Write(write)) => write,
        other => panic!("not a write: {other:?}"),
    }
}

#[tokio::test(start_paused = true)]
async fn a_caller_hears_saved_once_the_write_has_landed() {
    let (fake, mut heard, board, _) = ready().await;
    fake.writes([WriteOutcome::Applied { store_rev: 8 }]);
    let asked = ask_comment(&board, "done");
    let write = written(heard.recv().await);
    assert_eq!((write.board.as_str(), write.expected_rev, write.generation), ("b-1", 7, 1));
    assert_eq!(saved(asked.await.unwrap()), None);
}

#[tokio::test(start_paused = true)]
async fn a_write_whose_answer_is_lost_goes_again_after_a_second_the_same_and_after_three_every_three() {
    let (fake, mut heard, board, _) = ready().await;
    fake.writes([WriteOutcome::Unknown, WriteOutcome::Unknown, WriteOutcome::Unknown, WriteOutcome::Applied { store_rev: 8 }]);
    let asked = ask_comment(&board, "once");
    let first = written(heard.recv().await);
    let start = Instant::now();
    for (n, after) in [(2, SECOND), (3, 2 * SECOND)] {
        assert_eq!(written(heard.recv().await), first, "send {n}: the same id and bytes");
        assert_eq!(Instant::now() - start, after, "send {n}");
    }
    // The third answer lost: the caller hears it is not known to be saved,
    // and the write goes on at the slower pace.
    assert_eq!(saved(asked.await.unwrap()), Some(NotSaved::Unknown));
    assert_eq!(written(heard.recv().await), first);
    assert_eq!(Instant::now() - start, 5 * SECOND, "three seconds after the third");
}

#[tokio::test(start_paused = true)]
async fn a_refused_write_is_tried_again_after_three_seconds() {
    let (fake, mut heard, board, _) = ready().await;
    fake.writes([WriteOutcome::Refused(WriteRefusal::Busy)]);
    let asked = ask_comment(&board, "c");
    let first = written(heard.recv().await);
    let start = Instant::now();
    assert_eq!(saved(asked.await.unwrap()), Some(NotSaved::Busy));
    let again = written(heard.recv().await);
    assert_eq!(Instant::now() - start, 3 * SECOND);
    assert_ne!(again.id, first.id, "a new write, of what is held now");
}

#[tokio::test(start_paused = true)]
async fn a_lost_answer_met_by_a_conflict_is_settled_by_the_receipt_and_nothing_is_written_twice() {
    let (fake, mut heard, board, _) = ready().await;
    // Lost, and by the time it goes again its id has left the store's window.
    fake.writes([WriteOutcome::Unknown, WriteOutcome::Conflict]);
    let asked = ask_comment(&board, "once");
    let first = written(heard.recv().await);
    // The receipt is the write's own: it landed, the comment with it. Told
    // before the second write, whose answer sends the board to read at once.
    let landed = Task { comments: vec![keepdeck_tasks::domain::model::TaskComment { author_team_id: None, n: 1, at: 5_000, from: "user".into(), body: "once".into() }], ..task("task-1") };
    fake.loads([Some(stored(&first.id, landed))]);
    assert_eq!(written(heard.recv().await), first);
    assert_eq!(heard.recv().await, Some(Call::Load(1)));
    assert_eq!(saved(asked.await.unwrap()), None);
    let state = board.machine().state().borrow().value.clone();
    let Stage::Ready(held) = state.stage else { panic!("not ready") };
    assert_eq!(held.data.find("task-1").unwrap().comments.len(), 1);
    assert!(held.flight.is_none(), "nothing more to write");
}

#[tokio::test(start_paused = true)]
async fn a_write_refused_for_a_replaced_file_is_written_whole_over_the_new_one() {
    let (fake, mut heard, board, _) = ready().await;
    fake.writes([WriteOutcome::Stale { generation: 2 }]);
    let asked = ask_comment(&board, "kept");
    written(heard.recv().await);
    // The new file takes writes: the board reads it and writes all it holds.
    board.send(Event::StoreFacts { store: Store::Ready, generation: 2 });
    assert_eq!(heard.recv().await, Some(Call::Load(2)));
    let over = written(heard.recv().await);
    assert_eq!((over.generation, over.board.as_str(), over.expected_rev), (2, over.id.as_str(), 0), "a new board in the new file");
    assert!(over.change.tasks.iter().any(|write| write.task.id == "task-1" && write.arrives));
    assert_eq!(saved(asked.await.unwrap()), None);
}

#[tokio::test(start_paused = true)]
async fn a_read_that_panics_comes_back_as_a_failed_read_and_is_made_again_after_the_pause() {
    let (fake, mut heard) = Fake::new();
    fake.loads([None, Some(stored("req-0", task("task-1")))]);
    let (board, _) = started(Arc::clone(&fake), Start::Open);
    assert_eq!(heard.recv().await, Some(Call::Load(1)));
    let start = Instant::now();
    assert_eq!(heard.recv().await, Some(Call::Load(1)));
    assert_eq!(Instant::now() - start, 3 * SECOND);
    board.machine().state().wait_for(|at| matches!(at.value.stage, Stage::Ready(_))).await.expect("read the second time");
}

#[tokio::test(start_paused = true)]
async fn a_write_that_panics_is_an_answer_lost_and_goes_again_the_same_after_a_second() {
    let (fake, mut heard, board, _) = ready().await;
    fake.writes.lock().unwrap().push_back(None);
    let asked = ask_comment(&board, "once");
    let first = written(heard.recv().await);
    let start = Instant::now();
    assert_eq!(written(heard.recv().await), first, "it may have landed: the same id and bytes");
    assert_eq!(Instant::now() - start, SECOND);
    assert_eq!(saved(asked.await.unwrap()), None);
}

#[tokio::test(start_paused = true)]
async fn a_delete_however_slow_is_waited_for_and_never_told_refused_while_it_may_still_land() {
    let (fake, mut heard) = Fake::new();
    let (open, gate) = std::sync::mpsc::channel();
    *fake.delete_gate.lock().unwrap() = Some(gate);
    let (_, commands) = started(Arc::clone(&fake), Start::Open);
    assert_eq!(heard.recv().await, Some(Call::Load(1)));
    let forgot = tokio::spawn(async move { commands.request(|command| Event::Forget { command }).await });
    assert_eq!(heard.recv().await, Some(Call::Delete(1)));
    tokio::time::advance(60 * SECOND).await;
    for _ in 0..50 {
        tokio::task::yield_now().await;
    }
    assert!(!forgot.is_finished(), "no answer while the rows may still go");
    open.send(()).unwrap();
    assert_eq!(heard.recv().await, Some(Call::Generation));
    assert!(matches!(forgot.await.unwrap(), Response::Replied(Forgot::Dropped)));
}

#[tokio::test(start_paused = true)]
async fn a_forget_deletes_through_the_live_store_and_is_answered_once_the_file_is_confirmed() {
    let (fake, mut heard) = Fake::new();
    fake.generations.lock().unwrap().extend([2, 2]);
    let (_, commands) = started(Arc::clone(&fake), Start::Open);
    assert_eq!(heard.recv().await, Some(Call::Load(1)));
    let forgot = tokio::spawn(async move { commands.request(|command| Event::Forget { command }).await });
    assert_eq!(heard.recv().await, Some(Call::Delete(1)));
    // The store's file was replaced meanwhile: the rows are deleted again there.
    assert_eq!(heard.recv().await, Some(Call::Generation));
    assert_eq!(heard.recv().await, Some(Call::Delete(2)));
    assert_eq!(heard.recv().await, Some(Call::Generation));
    assert!(matches!(forgot.await.unwrap(), Response::Replied(Forgot::Dropped)));
}

/// What the page is sent, in order.
#[derive(Default)]
struct Page(Mutex<Vec<Published>>);

impl Channel for Page {
    fn send(&self, message: Published) {
        self.0.lock().unwrap().push(message);
    }
}

#[tokio::test(start_paused = true)]
async fn the_last_change_withdrawn_before_a_forget_reaches_the_page_though_only_the_end_is_published() {
    let (fake, mut heard, board, commands) = ready().await;
    // Refused, then met by a conflict: the receipt is another's, and its
    // board no longer holds the task the comment was on.
    fake.writes([WriteOutcome::Refused(WriteRefusal::Busy), WriteOutcome::Conflict]);
    fake.loads([Some(stored("another", task("task-2")))]);
    let asked = ask_comment(&board, "kept");
    written(heard.recv().await);
    assert_eq!(saved(asked.await.unwrap()), Some(NotSaved::Busy), "heard taken, not saved");
    written(heard.recv().await);
    assert_eq!(heard.recv().await, Some(Call::Load(1)));
    let mut states = board.machine().state();
    states.wait_for(|at| !at.value.notices.is_empty()).await.unwrap();
    let forgot = commands.request(|command| Event::Forget { command }).await;
    assert!(matches!(forgot, Response::Replied(Forgot::Dropped)));
    let notices = board.machine().state().borrow().value.notices.clone();
    assert_eq!(notices.len(), 1);
    let page = Arc::new(Page::default());
    let hub = Arc::new(Hub::default());
    hub.subscribe(page.clone());
    publish(board.machine().state(), hub, Arc::new(tokio::sync::watch::Sender::new(Showing::Nothing))).await;
    let project = "ws-1".to_string();
    assert_eq!(*page.0.lock().unwrap(), [Published::Withdrawn { project: project.clone(), life: 1, notices }, Published::Gone { project, life: 1 }]);
}
