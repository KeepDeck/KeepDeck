//! The registry on a real temporary base: what it adds to the boards'
//! machines — one instance per workspace, lives that never overlap, the
//! facts each instance starts on and hears after, a forget's three routes,
//! and the turn-off whole. The machine's own sequences after `Retire` are
//! pinned on its plain `update` and on the runtime (`tests/board_runtime.rs`).

use std::sync::atomic::Ordering;
use std::time::Duration;

use super::*;
use crate::domain::create::NewTask;
use crate::domain::machine::{Intent, Op, Store as Standing, Writable};
use crate::domain::model::Actor;
use crate::infrastructure::base::testing::{base, Claims, Open};
use crate::infrastructure::board::hub::Channel;
use crate::infrastructure::board::publisher::BoardStage;

/// A life's `Gone` the page holds, and the word that lets it go.
type Hold = ((String, u64), std::sync::mpsc::Receiver<()>);

/// What the page is sent, in order; it can hold a life's `Gone` until told
/// to let go, to keep that life standing at its end — off the runtime's
/// worker while it waits.
#[derive(Default)]
struct Page {
    heard: Mutex<Vec<Published>>,
    hold: Mutex<Option<Hold>>,
}

impl Channel for Page {
    fn send(&self, message: Published) {
        let held = {
            let mut hold = lock(&self.hold);
            let holds = hold.as_ref().is_some_and(|((ws, at), _)| matches!(&message, Published::Gone { ws: gone, life } if gone == ws && life == at));
            if holds {
                hold.take()
            } else {
                None
            }
        };
        if let Some((_, go)) = held {
            let _ = tokio::task::block_in_place(|| go.recv());
        }
        lock(&self.heard).push(message);
    }
}

impl Page {
    /// Holds the `Gone` of `ws`'s `life` until the sender returned is told.
    fn hold(&self, ws: &str, life: u64) -> std::sync::mpsc::Sender<()> {
        let (go, wait) = std::sync::mpsc::channel();
        *lock(&self.hold) = Some(((ws.to_string(), life), wait));
        go
    }

    fn heard(&self) -> Vec<Published> {
        lock(&self.heard).clone()
    }
}

/// A hub `page` is subscribed to.
fn hub_of(page: Arc<dyn Channel>) -> Arc<Hub> {
    let hub = Arc::new(Hub::default());
    hub.subscribe(page);
    hub
}

/// The lifecycle's facts, one stream per workspace.
#[derive(Default)]
struct Deck(Mutex<HashMap<String, watch::Sender<WorkspaceFacts>>>);

impl Deck {
    fn set(&self, ws: &str, facts: WorkspaceFacts) {
        let mut streams = lock(&self.0);
        streams.entry(ws.to_string()).or_insert_with(|| watch::Sender::new(facts.clone())).send_replace(facts);
    }
}

impl Workspaces for Deck {
    fn follow(&self, ws: &str) -> watch::Receiver<WorkspaceFacts> {
        let mut streams = lock(&self.0);
        streams.entry(ws.to_string()).or_insert_with(|| watch::Sender::new(WorkspaceFacts { teams: None, forgotten: false })).subscribe()
    }
}

struct World {
    _dir: tempfile::TempDir,
    base: Base,
    claims: Arc<Claims>,
    registry: Registry,
    page: Arc<Page>,
    deck: Arc<Deck>,
}

fn world() -> World {
    let (dir, base, claims) = base();
    let (page, deck) = (Arc::new(Page::default()), Arc::new(Deck::default()));
    let registry = Registry::new(base.clone(), "run-1", Arc::new(Open), hub_of(page.clone()), deck.clone());
    World { _dir: dir, base, claims, registry, page, deck }
}

/// The boards on through the registry, moved in.
async fn on(world: &World) {
    world.registry.enable().await.unwrap();
    world.base.import(&[], &[]).unwrap();
    world.base.activate().unwrap();
}

/// A root whose database is damaged: what a start over is made on.
fn damaged(base: &Base) {
    std::fs::create_dir_all(base.root()).unwrap();
    std::fs::write(base.root().join("tasks.db"), b"garbage that is not sqlite at all, for sure").unwrap();
}

/// The ask to make a task titled `title`.
fn create(title: &str) -> impl Fn(AskId) -> Event {
    let title = title.to_string();
    move |ask| {
        let task = NewTask { team_id: "team-1".into(), title: title.clone(), ..NewTask::default() };
        let op = Op::Create { task, uid: format!("uid-{title}") };
        Event::Intent(Box::new(Intent { ask, actor: Actor::User, closing: false, roster: vec![], op, at: 5_000 }))
    }
}

/// The keys of the tasks an ask made, saved.
fn made(response: Result<Response<Answer>, Off>) -> Vec<String> {
    match response {
        Ok(Response::Replied(Answer::Applied { tasks, unsaved: None, .. })) => tasks.iter().map(|touched| touched.task.id.clone()).collect(),
        other => panic!("not saved: {other:?}"),
    }
}

fn instance(registry: &Registry, ws: &str) -> Instance {
    lock(&registry.0.boards).live.get(ws).cloned().expect("an instance")
}

fn lives(registry: &Registry, ws: &str) -> u64 {
    lock(&registry.0.boards).lives.get(ws).copied().unwrap_or(0)
}

/// Waits until `board`'s life is at its end.
async fn ended(board: &Instance) {
    let mut states = board.asks.machine().state();
    let _ = states.wait_for(|at| matches!(at.value.stage, Stage::Done { .. })).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn two_asks_and_a_forget_at_once_meet_one_instance() {
    let world = world();
    on(&world).await;
    let registry = &world.registry;
    let (first, second, forgot) = tokio::join!(registry.ask("ws-1", create("a")), registry.ask("ws-1", create("b")), registry.forget("ws-1"));
    assert_eq!(forgot, Response::Replied(Forgot::Dropped));
    assert!(matches!((first, second), (Ok(Response::Replied(_)), Ok(Response::Replied(_)))), "both answered by it");
    assert_eq!(lives(registry, "ws-1"), 1, "one life");
}

/// The titles of a board as it is read.
fn titles(reading: Reading<'_>) -> (u64, Vec<String>) {
    (reading.life, reading.held.data.tasks().iter().map(|task| task.title.clone()).collect())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_board_is_read_past_its_loading_and_refused_as_an_ask_is() {
    let world = world();
    assert_eq!(world.registry.read("ws-1", false, titles).await.err(), Some(Unread::Off), "with the boards off none is started");
    on(&world).await;
    made(world.registry.ask("ws-1", create("a")).await);
    let read = world.registry.read("ws-1", false, |reading| (reading.version > 0, titles(reading))).await;
    assert_eq!(read, Ok((true, (1, vec!["a".to_string()]))));
    let closing = world.registry.read("ws-1", true, titles).await;
    assert_eq!(closing.err(), Some(Unread::Refused(BoardRefusal::Closing)), "a caller closing reads nothing");
    world.deck.set("ws-2", WorkspaceFacts { teams: None, forgotten: true });
    assert_eq!(world.registry.read("ws-2", false, titles).await.err(), Some(Unread::Refused(BoardRefusal::Forgotten)));
}

/// A board asked for before its store's boards have moved in waits for the
/// move and then reads them: the moved board is the one it holds, and its
/// write lands on that board's row — never on a second one.
#[tokio::test(flavor = "multi_thread")]
async fn a_board_read_before_the_move_holds_the_boards_moved_in() {
    use crate::infrastructure::store::{StoredBoard, StoredTask};
    let world = world();
    world.registry.enable().await.unwrap();
    let reading = tokio::spawn({
        let registry = world.registry.clone();
        async move { registry.read("ws-1", false, titles).await }
    });
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!reading.is_finished(), "nothing read before the move");
    let moved = StoredTask {
        uid: "uid-moved".into(),
        key: "task-1".into(),
        old_keys: vec![],
        team_id: Some("team-1".into()),
        title: "moved".into(),
        body: String::new(),
        body_v: 1,
        kind: "task".into(),
        status: "todo".into(),
        priority: "normal".into(),
        assignee: None,
        author: "lead".into(),
        created: 1_000,
        updated: 1_000,
        rev: 0,
        labels: vec![],
        artifacts: vec![],
        comments: vec![],
        log: vec![],
        briefs: vec![],
        created_rev: 0,
        comment_revs: vec![],
        log_revs: vec![],
    };
    let board = StoredBoard { board: "b-ws-1".into(), workspace: Some("ws-1".into()), next_id: 2, rev: 0, receipt: None, tasks: vec![moved], relations: vec![] };
    world.base.import(&[board], &[]).unwrap();
    world.base.activate().unwrap();
    let read = tokio::time::timeout(Duration::from_secs(5), reading).await.expect("read once moved").unwrap();
    assert_eq!(read, Ok((1, vec!["moved".to_string()])), "the board moved in");
    assert_eq!(made(world.registry.ask("ws-1", create("b")).await), ["task-2"], "a write lands");
    let rows = world.base.with_store(|store| store.load_all()).unwrap();
    assert_eq!(rows.iter().filter(|row| row.workspace.as_deref() == Some("ws-1")).count(), 1, "one row for the workspace");
}

/// The board of a store whose database is damaged answers at once that it
/// cannot be read, saying why: what a person opening Tasks to restore meets.
#[tokio::test(flavor = "multi_thread")]
async fn a_board_of_a_damaged_store_is_refused_as_unreadable_at_once() {
    let world = world();
    damaged(&world.base);
    world.registry.enable().await.unwrap();
    let asked = tokio::time::timeout(Duration::from_secs(5), world.registry.ask("ws-1", create("a"))).await.expect("answered");
    let unreadable = matches!(&asked, Ok(Response::Replied(Answer::Refused { refusal: Refusal::Board(BoardRefusal::Unreadable { fault: crate::domain::machine::LoadFault::Failed { .. } }) })));
    assert!(unreadable, "{asked:?}");
    assert_eq!(opened(&world.registry, "ws-1").await, Ok(1), "and is shown so to the page");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_read_meeting_a_life_over_is_answered_by_the_next() {
    let world = world();
    on(&world).await;
    made(world.registry.ask("ws-1", create("a")).await);
    let go = world.page.hold("ws-1", 1);
    let old = instance(&world.registry, "ws-1");
    let disabling = tokio::spawn({
        let registry = world.registry.clone();
        async move { registry.disable().await }
    });
    ended(&old).await;
    world.base.enable().unwrap();
    let reading = tokio::spawn({
        let registry = world.registry.clone();
        async move { registry.read("ws-1", false, titles).await }
    });
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!reading.is_finished(), "told the life closed, it waits for the next");
    go.send(()).unwrap();
    assert_eq!(reading.await.unwrap(), Ok((2, vec!["a".to_string()])), "the next life, its board read whole");
    disabling.await.unwrap();
}

/// What opening `ws` answers, in good time.
async fn opened(registry: &Registry, ws: &str) -> Result<u64, Unread> {
    tokio::time::timeout(Duration::from_secs(5), registry.open(ws)).await.expect("answered")
}

/// A page that holds its first message until told, and then takes it — or
/// breaks its sender on it.
struct Gate {
    go: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
    breaks: bool,
    heard: Mutex<Vec<Published>>,
}

impl Channel for Gate {
    fn send(&self, message: Published) {
        let first = lock(&self.go).take();
        if let Some(go) = first {
            let _ = tokio::task::block_in_place(|| go.recv());
            if self.breaks {
                panic!("the page broke its sender");
            }
        }
        lock(&self.heard).push(message);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_board_is_opened_once_the_page_was_handed_it_and_refused_once_its_publisher_broke() {
    for breaks in [false, true] {
        let (go, wait) = std::sync::mpsc::channel();
        let gate = Arc::new(Gate { go: Mutex::new(Some(wait)), breaks, heard: Mutex::default() });
        let (_dir, _base, _, registry) = over(gate.clone(), Arc::new(Deck::default())).await;
        let opening = tokio::spawn({
            let registry = registry.clone();
            async move { registry.open("ws-1").await }
        });
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(!opening.is_finished(), "the page not yet handed the board, it is not said open");
        go.send(()).unwrap();
        let answer = tokio::time::timeout(Duration::from_secs(5), opening).await.expect("answered").unwrap();
        if breaks {
            assert_eq!(answer, Err(Unread::Unpublished), "broken on the way: nothing more of the life will come");
            assert!(registry.read("ws-1", false, titles).await.is_ok(), "its board still answers reads");
        } else {
            assert_eq!(answer, Ok(1));
            let heard = lock(&gate.heard).clone();
            assert!(heard.iter().any(|message| matches!(message, Published::Board { life: 1, stage: BoardStage::Ready { .. }, .. })), "{heard:?}");
        }
    }
}

/// A board of `ws` the store holds but cannot read: a task in no status.
fn unreadable(base: &Base, ws: &str) {
    use crate::infrastructure::base::Writer;
    use crate::infrastructure::store::{BoardChange, ChangeSet, TaskWrite};
    let task = TaskWrite {
        uid: "uid-a".into(),
        board_pos: 0,
        team_id: Some("team-1".into()),
        title: "t".into(),
        body: String::new(),
        body_v: 1,
        kind: "task".into(),
        status: "bogus".into(),
        priority: "normal".into(),
        assignee: None,
        author: "lead".into(),
        created: 1,
        updated: 1,
        key: Some("task-1".into()),
        labels: None,
        artifacts: None,
        comments: vec![],
        log: vec![],
        briefs: vec![],
    };
    let board = BoardChange {
        board: format!("b-{ws}"),
        workspace: Some(ws.into()),
        expected_rev: 0,
        next_id: 2,
        tasks: vec![task],
        removed: vec![],
        relations_put: vec![],
        relations_removed: vec![],
    };
    base.apply(&Open, &Writer::workspace(ws), &ChangeSet { request_id: "r1".into(), boards: vec![board] }).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_board_that_cannot_be_read_is_opened_and_a_forgotten_one_is_refused() {
    let world = world();
    on(&world).await;
    unreadable(&world.base, "ws-1");
    assert_eq!(opened(&world.registry, "ws-1").await, Ok(1), "shown so to the page");
    let read = world.registry.read("ws-1", false, titles).await;
    assert!(matches!(read, Err(Unread::Refused(BoardRefusal::Unreadable { .. }))), "but not read");
    world.deck.set("ws-2", WorkspaceFacts { teams: None, forgotten: true });
    assert_eq!(opened(&world.registry, "ws-2").await, Err(Unread::Refused(BoardRefusal::Forgotten)));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_open_meeting_a_life_over_opens_the_next_once_that_one_is_let_go() {
    let world = world();
    on(&world).await;
    made(world.registry.ask("ws-1", create("a")).await);
    let go = world.page.hold("ws-1", 1);
    let old = instance(&world.registry, "ws-1");
    let disabling = tokio::spawn({
        let registry = world.registry.clone();
        async move { registry.disable().await }
    });
    ended(&old).await;
    world.base.enable().unwrap();
    let opening = tokio::spawn({
        let registry = world.registry.clone();
        async move { registry.open("ws-1").await }
    });
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!opening.is_finished(), "told the life closed, it waits for the next");
    go.send(()).unwrap();
    assert_eq!(opening.await.unwrap(), Ok(2));
    disabling.await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_life_whose_publisher_broke_is_refused_its_opening_only_where_it_would_open() {
    let page = Arc::new(Breaking { always: true, ..Breaking::default() });
    let (_dir, base, _, registry) = over(page, Arc::new(Deck::default())).await;
    assert_eq!(opened(&registry, "ws-1").await, Err(Unread::Unpublished));
    let board = instance(&registry, "ws-1");
    board.showing.clone().wait_for(|showing| *showing == Showing::Broke).await.unwrap();
    // Its forget held behind a write in the store: the life stands,
    // forgetting, its publisher broken.
    let (inside, entered) = std::sync::mpsc::channel();
    let (go, wait) = std::sync::mpsc::channel();
    let writing = std::thread::spawn({
        let base = base.clone();
        let holding = Holding { inside, go: Mutex::new(Some(wait)) };
        let hold = crate::infrastructure::store::ChangeSet { request_id: "hold".into(), boards: vec![] };
        move || base.apply(&holding, &crate::infrastructure::base::Writer::workspace("ws-x"), &hold)
    });
    tokio::task::block_in_place(|| entered.recv()).unwrap();
    let forgetting = tokio::spawn({
        let registry = registry.clone();
        async move { registry.forget("ws-1").await }
    });
    let mut states = board.asks.machine().state();
    states.wait_for(|at| matches!(at.value.stage, Stage::Forgetting(_))).await.unwrap();
    assert_eq!(opened(&registry, "ws-1").await, Err(Unread::Refused(BoardRefusal::Forgotten)), "the board's own refusal first");
    go.send(()).unwrap();
    let _ = writing.join().unwrap();
    assert_eq!(forgetting.await.unwrap(), Response::Replied(Forgot::Dropped));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_life_that_ends_before_the_page_was_shown_its_board_leaves_the_opening_to_the_next() {
    let (go, wait) = std::sync::mpsc::channel();
    let gate = Arc::new(Gate { go: Mutex::new(Some(wait)), breaks: false, heard: Mutex::default() });
    let (_dir, _base, _, registry) = over(gate.clone(), Arc::new(Deck::default())).await;
    // The publisher held at the life's first word; the board met ready.
    let opening = tokio::spawn({
        let registry = registry.clone();
        async move { registry.open("ws-1").await }
    });
    let start = std::time::Instant::now();
    while !lock(&registry.0.boards).live.contains_key("ws-1") {
        assert!(start.elapsed() < Duration::from_secs(5), "started for the opening");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let board = instance(&registry, "ws-1");
    board.asks.machine().state().wait_for(|at| matches!(at.value.stage, Stage::Ready(_))).await.unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;
    // Turned off, the life ends while the page has seen none of it.
    let disabling = tokio::spawn({
        let registry = registry.clone();
        async move { registry.disable().await }
    });
    ended(&board).await;
    assert!(!opening.is_finished());
    go.send(()).unwrap();
    let answer = tokio::time::timeout(Duration::from_secs(5), opening).await.expect("answered").unwrap();
    assert_eq!(answer, Err(Unread::Off), "not said shown: the next life is asked for, and the boards are off");
    disabling.await.unwrap();
    let heard = lock(&gate.heard).clone();
    assert!(!heard.iter().any(|message| matches!(message, Published::Board { stage: BoardStage::Ready { .. }, .. })), "{heard:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn with_the_boards_off_an_ask_starts_no_board() {
    let world = world();
    // A board started would read off, end, answer that its life closed, and
    // the ask would go to the next one, for ever.
    let asked = tokio::time::timeout(Duration::from_secs(5), world.registry.ask("ws-1", create("a"))).await.expect("answered");
    assert_eq!(asked.err(), Some(Off));
    assert_eq!((lives(&world.registry, "ws-1"), world.page.heard()), (0, vec![]), "no life, nothing told");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_board_starts_on_the_store_s_latest_facts_and_hears_each_change_after() {
    let world = world();
    damaged(&world.base);
    world.registry.enable().await.unwrap();
    let before = world.registry.find("ws-1", Start::Open).unwrap();
    let first = before.asks.machine().state().borrow().value.facts.clone();
    assert_eq!((first.store, first.generation), (Standing::Damaged, 1));
    world.base.start_empty(5).unwrap();
    let pending = Standing::Ready { writable: Writable::Pending };
    let mut states = before.asks.machine().state();
    let heard = states.wait_for(|at| at.value.facts.generation == 2).await.unwrap().value.facts.store;
    assert_eq!(heard, pending, "the replacement reached the board started before it");
    let after = world.registry.find("ws-2", Start::Open).unwrap();
    let first = after.asks.machine().state().borrow().value.facts.clone();
    assert_eq!((first.store, first.generation), (pending, 2), "and one started after starts on it");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_board_is_told_only_of_changes_that_are_its_own() {
    let world = world();
    on(&world).await;
    made(world.registry.ask("ws-1", create("a")).await);
    let board = instance(&world.registry, "ws-1");
    let version = board.asks.machine().state().borrow().version;
    // The store's housekeeping says the same again; another workspace moves.
    world.base.status().unwrap();
    world.base.status().unwrap();
    world.deck.set("ws-2", WorkspaceFacts { teams: Some(BTreeSet::new()), forgotten: false });
    world.deck.set("ws-1", WorkspaceFacts { teams: Some(BTreeSet::from(["team-1".to_string()])), forgotten: false });
    let mut states = board.asks.machine().state();
    let at = states.wait_for(|at| at.value.facts.teams.is_some()).await.unwrap().version;
    assert_eq!(at, version + 1, "one change, its own");
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(board.asks.machine().state().borrow().version, version + 1, "and nothing else");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_life_starts_only_once_the_last_is_let_go_and_reads_what_it_wrote() {
    let world = world();
    on(&world).await;
    assert_eq!(made(world.registry.ask("ws-1", create("a")).await), ["task-1"]);
    world.registry.disable().await;
    world.registry.enable().await.unwrap();
    assert_eq!(made(world.registry.ask("ws-1", create("b")).await), ["task-2"], "the next key: the first life's write was read");
    assert_eq!(lives(&world.registry, "ws-1"), 2);
    let heard = world.page.heard();
    let gone = heard.iter().position(|message| *message == Published::Gone { ws: "ws-1".into(), life: 1 }).expect("the first life gone");
    let first_of_next = heard.iter().position(|message| matches!(message, Published::Board { life: 2, .. })).expect("the next life");
    let of_life = |message: &Published| match message {
        Published::Board { life, .. } | Published::Withdrawn { life, .. } | Published::Gone { life, .. } => *life,
        Published::Delta(delta) => delta.life,
        Published::Store { .. } => unreachable!("no store's publisher here"),
    };
    assert!(heard[..gone].iter().all(|message| of_life(message) == 1), "{heard:?}");
    assert!(gone < first_of_next, "every message of a life before its Gone, and its Gone before the next: {heard:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_ask_meeting_a_life_over_goes_to_the_next_once_that_one_is_let_go() {
    let world = world();
    on(&world).await;
    made(world.registry.ask("ws-1", create("a")).await);
    let old = instance(&world.registry, "ws-1");
    let go = world.page.hold("ws-1", 1);
    let disabling = tokio::spawn({
        let registry = world.registry.clone();
        async move { registry.disable().await }
    });
    ended(&old).await;
    // Turned on again behind the registry's back, while the old life stands
    // at its end.
    world.base.enable().unwrap();
    let asking = tokio::spawn({
        let registry = world.registry.clone();
        async move { registry.ask("ws-1", create("b")).await }
    });
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!asking.is_finished(), "told the life closed, it waits for it to be let go");
    go.send(()).unwrap();
    assert_eq!(made(asking.await.unwrap()), ["task-2"]);
    assert_eq!(lives(&world.registry, "ws-1"), 2);
    disabling.await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_forget_meeting_a_life_turned_off_or_never_read_goes_to_the_next() {
    let world = world();
    on(&world).await;
    made(world.registry.ask("ws-1", create("a")).await);
    // Turned off: the forget goes to a life started for it, which deletes
    // cold — the boards are off.
    let go = world.page.hold("ws-1", 1);
    let old = instance(&world.registry, "ws-1");
    let disabling = tokio::spawn({
        let registry = world.registry.clone();
        async move { registry.disable().await }
    });
    ended(&old).await;
    let forgetting = tokio::spawn({
        let registry = world.registry.clone();
        async move { registry.forget("ws-1").await }
    });
    tokio::time::sleep(Duration::from_millis(100)).await;
    go.send(()).unwrap();
    assert_eq!(forgetting.await.unwrap(), Response::Replied(Forgot::Dropped));
    assert_eq!(lives(&world.registry, "ws-1"), 2);
    disabling.await.unwrap();
    // Forgotten before it was read: the same.
    world.registry.enable().await.unwrap();
    world.deck.set("ws-2", WorkspaceFacts { teams: None, forgotten: true });
    let go = world.page.hold("ws-2", 1);
    let refused = world.registry.ask("ws-2", create("a")).await;
    assert!(matches!(refused, Ok(Response::Replied(Answer::Refused { refusal: Refusal::Board(BoardRefusal::Forgotten) }))), "{refused:?}");
    let forgetting = tokio::spawn({
        let registry = world.registry.clone();
        async move { registry.forget("ws-2").await }
    });
    tokio::time::sleep(Duration::from_millis(100)).await;
    go.send(()).unwrap();
    assert_eq!(forgetting.await.unwrap(), Response::Replied(Forgot::Dropped));
    assert_eq!(lives(&world.registry, "ws-2"), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_forget_meeting_a_board_already_deleted_is_answered_by_it() {
    let world = world();
    on(&world).await;
    made(world.registry.ask("ws-1", create("a")).await);
    let go = world.page.hold("ws-1", 1);
    let forgetting = tokio::spawn({
        let registry = world.registry.clone();
        async move { registry.forget("ws-1").await }
    });
    ended(&instance(&world.registry, "ws-1")).await;
    assert_eq!(world.registry.forget("ws-1").await, Response::Replied(Forgot::Dropped), "the life that deleted it says so");
    go.send(()).unwrap();
    assert_eq!(forgetting.await.unwrap(), Response::Replied(Forgot::Dropped));
    assert_eq!(lives(&world.registry, "ws-1"), 1);
}

/// A page that makes its sender panic: at its first message, or at every one.
#[derive(Default)]
struct Breaking {
    always: bool,
    broke: std::sync::atomic::AtomicBool,
    heard: Mutex<Vec<Published>>,
}

impl Channel for Breaking {
    fn send(&self, message: Published) {
        if !self.broke.swap(true, Ordering::SeqCst) || self.always {
            panic!("the page broke its sender");
        }
        lock(&self.heard).push(message);
    }
}

/// A registry over `page` and `deck`, the boards on and moved in.
async fn over(page: Arc<dyn Channel>, deck: Arc<Deck>) -> (tempfile::TempDir, Base, Arc<Claims>, Registry) {
    let (dir, base, claims) = base();
    let registry = Registry::new(base.clone(), "run-1", Arc::new(Open), hub_of(page), deck);
    registry.enable().await.unwrap();
    base.import(&[], &[]).unwrap();
    base.activate().unwrap();
    (dir, base, claims, registry)
}

/// The boards on and moved in, over a page that breaks.
async fn breaking(always: bool) -> (tempfile::TempDir, Base, Arc<Claims>, Registry, Arc<Breaking>) {
    let page = Arc::new(Breaking { always, ..Breaking::default() });
    let (dir, base, claims, registry) = over(page.clone(), Arc::new(Deck::default())).await;
    (dir, base, claims, registry, page)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_life_whose_publisher_breaks_is_said_gone_and_goes_on_to_its_end() {
    let (_dir, _base, _, registry, page) = breaking(false).await;
    assert_eq!(made(registry.ask("ws-1", create("a")).await), ["task-1"], "its board still answers");
    // Said once the broken publisher is seen gone, which the answer does
    // not wait for.
    let start = std::time::Instant::now();
    while lock(&page.heard).is_empty() {
        assert!(start.elapsed() < Duration::from_secs(5), "the page is told the life is gone");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(*lock(&page.heard), [Published::Gone { ws: "ws-1".into(), life: 1 }], "said by its end, since the publisher could not");
    assert!(lock(&registry.0.boards).live.contains_key("ws-1"), "the life stands until it ends");
    registry.disable().await;
    assert!(lock(&registry.0.boards).live.is_empty(), "retired with the rest, and let go");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_life_whose_page_breaks_at_every_word_is_let_go_at_its_end_all_the_same() {
    let (_dir, _base, claims, registry, _page) = breaking(true).await;
    assert_eq!(made(registry.ask("ws-1", create("a")).await), ["task-1"]);
    assert!(lock(&registry.0.boards).live.contains_key("ws-1"), "neither let go early");
    registry.disable().await;
    assert!(lock(&registry.0.boards).live.is_empty(), "nor kept for ever");
    let start = std::time::Instant::now();
    while claims.held() {
        assert!(start.elapsed() < Duration::from_secs(5), "the claim is let go");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_life_is_told_released_only_together_with_its_entry_taken_out() {
    let world = world();
    on(&world).await;
    made(world.registry.ask("ws-1", create("a")).await);
    let board = instance(&world.registry, "ws-1");
    // The registry's lock held elsewhere while the life ends.
    let (taken, held) = std::sync::mpsc::channel();
    let (free, wait) = std::sync::mpsc::channel::<()>();
    let holder = std::thread::spawn({
        let registry = world.registry.clone();
        move || {
            let _boards = lock(&registry.0.boards);
            taken.send(()).unwrap();
            // Lets go by itself in the end: where the life's end holds the
            // only worker, the test then fails rather than hangs.
            let _ = wait.recv_timeout(Duration::from_secs(5));
        }
    });
    held.recv().unwrap();
    board.asks.send(Event::Retire { generation: 1 });
    // Its end waits for the lock on a worker of its own: bounded, to fail
    // rather than hang where there is none to spare.
    let patience = Duration::from_secs(5);
    tokio::time::timeout(patience, ended(&board)).await.expect("the life ended");
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!*board.released.borrow(), "not released while its entry cannot be taken out");
    free.send(()).unwrap();
    holder.join().unwrap();
    tokio::time::timeout(patience, board.released()).await.expect("released once the lock is free");
    assert!(lock(&world.registry.0.boards).live.is_empty(), "whoever hears it released finds the workspace free");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_registry_let_go_lets_its_boards_go_with_it() {
    let World { _dir, base, claims, registry, .. } = world();
    registry.enable().await.unwrap();
    base.import(&[], &[]).unwrap();
    base.activate().unwrap();
    made(registry.ask("ws-1", create("a")).await);
    drop(registry);
    base.retire().unwrap();
    let start = std::time::Instant::now();
    while claims.held() {
        assert!(start.elapsed() < Duration::from_secs(5), "nothing left holding the board's store");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// A turn-on comes after the turn-off under way.
#[tokio::test(flavor = "multi_thread")]
async fn a_turn_on_waits_for_the_turn_off_under_way() {
    let world = world();
    on(&world).await;
    made(world.registry.ask("ws-1", create("a")).await);
    let go = world.page.hold("ws-1", 1);
    let disabling = tokio::spawn({
        let registry = world.registry.clone();
        async move { registry.disable().await }
    });
    ended(&instance(&world.registry, "ws-1")).await;
    let enabling = tokio::spawn({
        let registry = world.registry.clone();
        async move { registry.enable().await }
    });
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!enabling.is_finished(), "a turn-on comes after the turn-off");
    assert!(world.base.lease().is_err(), "and the boards are off meanwhile");
    go.send(()).unwrap();
    disabling.await.unwrap();
    enabling.await.unwrap().unwrap();
    assert!(world.base.lease().is_ok());
}

/// Holds the store's lock while a write is in it, until told to let go: at
/// the first of the fence's questions about it, which are asked in the lock.
struct Holding {
    inside: std::sync::mpsc::Sender<()>,
    go: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
}

impl Fence for Holding {
    fn admits(&self, _: &crate::infrastructure::base::Writer) -> bool {
        if let Some(go) = lock(&self.go).take() {
            self.inside.send(()).unwrap();
            go.recv().unwrap();
        }
        true
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_retiring_board_answers_reads() {
    let (_dir, base, _) = base();
    let (inside, entered) = std::sync::mpsc::channel();
    let (go, wait) = std::sync::mpsc::channel();
    let fence = Arc::new(Holding { inside, go: Mutex::new(Some(wait)) });
    let registry = Registry::new(base.clone(), "run-1", fence, hub_of(Arc::new(Page::default())), Arc::new(Deck::default()));
    registry.enable().await.unwrap();
    base.import(&[], &[]).unwrap();
    base.activate().unwrap();
    let asking = tokio::spawn({
        let registry = registry.clone();
        async move { registry.ask("ws-1", create("a")).await }
    });
    // Its write held in the store while it retires.
    tokio::task::block_in_place(|| entered.recv()).unwrap();
    let board = instance(&registry, "ws-1");
    // The store's lock is held: its generation is read off the board's facts.
    let generation = board.asks.machine().state().borrow().value.facts.generation;
    board.asks.send(Event::Retire { generation });
    let mut states = board.asks.machine().state();
    states.wait_for(|at| matches!(at.value.stage, Stage::Retiring { .. })).await.unwrap();
    assert_eq!(registry.read("ws-1", false, titles).await, Ok((1, vec!["a".to_string()])), "it holds its board: it is read");
    go.send(()).unwrap();
    made(asking.await.unwrap());
    ended(&board).await;
}

/// A board that took its lease while the turn-off waited for the store's
/// lock is retired with the rest: the boards are collected after the switch
/// went off.
#[tokio::test(flavor = "multi_thread")]
async fn a_board_started_while_the_turn_off_waited_for_the_store_is_retired_too() {
    let world = world();
    on(&world).await;
    made(world.registry.ask("ws-1", create("a")).await);
    let (inside, entered) = std::sync::mpsc::channel();
    let (go, wait) = std::sync::mpsc::channel();
    let writing = std::thread::spawn({
        let base = world.base.clone();
        let holding = Holding { inside, go: Mutex::new(Some(wait)) };
        let hold = crate::infrastructure::store::ChangeSet { request_id: "hold".into(), boards: vec![] };
        move || base.apply(&holding, &crate::infrastructure::base::Writer::workspace("ws-x"), &hold)
    });
    entered.recv().unwrap();
    let disabling = tokio::spawn({
        let registry = world.registry.clone();
        async move { registry.disable().await }
    });
    // The turn-off is behind the store's lock, the switch still on.
    tokio::time::sleep(Duration::from_millis(100)).await;
    let asking = tokio::spawn({
        let registry = world.registry.clone();
        async move { registry.ask("ws-2", create("b")).await }
    });
    let start = std::time::Instant::now();
    while !lock(&world.registry.0.boards).live.contains_key("ws-2") {
        assert!(start.elapsed() < Duration::from_secs(5), "the ask took its lease while the switch was still on");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    go.send(()).unwrap();
    let _ = writing.join().unwrap();
    disabling.await.unwrap();
    // However the race for its board went, the ask is told off, or answered
    // saved: a write taken before `Retire` is written while the board retires.
    let asked = asking.await.unwrap();
    let off = Answer::Refused { refusal: Refusal::Board(BoardRefusal::Off) };
    assert!(matches!(&asked, Err(Off) | Ok(Response::Replied(Answer::Applied { unsaved: None, .. }))) || asked == Ok(Response::Replied(off)), "{asked:?}");
    assert!(lock(&world.registry.0.boards).live.is_empty(), "retired with the rest, and let go");
    assert!(world.base.lease().is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_turn_off_waits_for_an_open_recovery_and_then_nothing_holds_the_store() {
    let world = world();
    damaged(&world.base);
    world.registry.enable().await.unwrap();
    world.base.start_empty(5).unwrap();
    // A board asked for while its boards move in waits for the move.
    let asking = tokio::spawn({
        let registry = world.registry.clone();
        async move { registry.ask("ws-1", create("a")).await }
    });
    let start = std::time::Instant::now();
    while !lock(&world.registry.0.boards).live.contains_key("ws-1") {
        assert!(start.elapsed() < Duration::from_secs(5), "started for the ask");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let disabling = tokio::spawn({
        let registry = world.registry.clone();
        async move { registry.disable().await }
    });
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!disabling.is_finished(), "the recovery is open");
    assert!(!asking.is_finished(), "nor is the board read before its move");
    assert!(world.base.lease().is_ok(), "its move needs the boards on");
    world.base.import(&[], &[]).unwrap();
    world.base.activate().unwrap();
    disabling.await.unwrap();
    let asked = asking.await.unwrap();
    let off = Ok(Response::Replied(Answer::Refused { refusal: Refusal::Board(BoardRefusal::Off) }));
    assert!(matches!(&asked, Ok(Response::Replied(Answer::Applied { .. }))) || asked == off || asked == Err(Off), "{asked:?}");
    assert!(world.base.lease().is_err());
    assert_eq!(world.page.heard().last(), Some(&Published::Gone { ws: "ws-1".into(), life: 1 }));
    // Its links stopped, nothing holds the machine, its store or its claim.
    let start = std::time::Instant::now();
    while world.claims.held() {
        assert!(start.elapsed() < Duration::from_secs(5), "the claim is let go");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(world.claims.taken.load(Ordering::SeqCst), 1);
}

mod doors;
