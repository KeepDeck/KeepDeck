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

/// What the page is sent, in order; it can hold a life's `Gone` until told
/// to let go, to keep that life standing at its end.
#[derive(Default)]
struct Page {
    heard: Mutex<Vec<Published>>,
    hold: Mutex<Option<(u64, std::sync::mpsc::Receiver<()>)>>,
}

impl Sink for Page {
    fn send(&self, message: Published) {
        let held = {
            let mut hold = lock(&self.hold);
            let holds = hold.as_ref().is_some_and(|(at, _)| matches!(&message, Published::Gone { life, .. } if life == at));
            if holds {
                hold.take()
            } else {
                None
            }
        };
        if let Some((_, go)) = held {
            let _ = go.recv();
        }
        lock(&self.heard).push(message);
    }
}

impl Page {
    /// Holds `life`'s `Gone` until the sender returned is told.
    fn hold(&self, life: u64) -> std::sync::mpsc::Sender<()> {
        let (go, wait) = std::sync::mpsc::channel();
        *lock(&self.hold) = Some((life, wait));
        go
    }

    fn heard(&self) -> Vec<Published> {
        lock(&self.heard).clone()
    }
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
    let registry = Registry::new(base.clone(), "run-1", Arc::new(Open), page.clone(), deck.clone());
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
        Ok(Response::Replied(Answer::Applied { tasks, unsaved: None, .. })) => tasks.iter().map(|task| task.id.clone()).collect(),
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
    assert_eq!(forgot, Forgot::Dropped);
    assert!(matches!((first, second), (Ok(Response::Replied(_)), Ok(Response::Replied(_)))), "both answered by it");
    assert_eq!(lives(registry, "ws-1"), 1, "one life");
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
    assert!(heard[..gone].iter().all(|message| matches!(message, Published::Board { life: 1, .. } | Published::Withdrawn { life: 1, .. })));
    assert!(gone < first_of_next, "every message of a life before its Gone, and its Gone before the next: {heard:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_ask_meeting_a_life_over_goes_to_the_next_once_that_one_is_let_go() {
    let world = world();
    on(&world).await;
    made(world.registry.ask("ws-1", create("a")).await);
    let old = instance(&world.registry, "ws-1");
    let go = world.page.hold(1);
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
    let go = world.page.hold(1);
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
    assert_eq!(forgetting.await.unwrap(), Forgot::Dropped);
    assert_eq!(lives(&world.registry, "ws-1"), 2);
    disabling.await.unwrap();
    // Forgotten before it was read: the same.
    world.registry.enable().await.unwrap();
    world.deck.set("ws-2", WorkspaceFacts { teams: None, forgotten: true });
    let go = world.page.hold(1);
    let refused = world.registry.ask("ws-2", create("a")).await;
    assert!(matches!(refused, Ok(Response::Replied(Answer::Refused { refusal: Refusal::Board(BoardRefusal::Forgotten) }))), "{refused:?}");
    let forgetting = tokio::spawn({
        let registry = world.registry.clone();
        async move { registry.forget("ws-2").await }
    });
    tokio::time::sleep(Duration::from_millis(100)).await;
    go.send(()).unwrap();
    assert_eq!(forgetting.await.unwrap(), Forgot::Dropped);
    assert_eq!(lives(&world.registry, "ws-2"), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_forget_meeting_a_board_already_deleted_is_answered_by_it() {
    let world = world();
    on(&world).await;
    made(world.registry.ask("ws-1", create("a")).await);
    let go = world.page.hold(1);
    let forgetting = tokio::spawn({
        let registry = world.registry.clone();
        async move { registry.forget("ws-1").await }
    });
    ended(&instance(&world.registry, "ws-1")).await;
    assert_eq!(world.registry.forget("ws-1").await, Forgot::Dropped, "the life that deleted it says so");
    go.send(()).unwrap();
    assert_eq!(forgetting.await.unwrap(), Forgot::Dropped);
    assert_eq!(lives(&world.registry, "ws-1"), 1);
}

/// A page whose first message makes its sender panic.
#[derive(Default)]
struct Breaking {
    broke: std::sync::atomic::AtomicBool,
    heard: Mutex<Vec<Published>>,
}

impl Sink for Breaking {
    fn send(&self, message: Published) {
        if !self.broke.swap(true, Ordering::SeqCst) {
            panic!("the page broke its sender");
        }
        lock(&self.heard).push(message);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_life_whose_publisher_breaks_is_said_gone_and_let_go_all_the_same() {
    let (_dir, base, _) = base();
    let page = Arc::new(Breaking::default());
    let registry = Registry::new(base.clone(), "run-1", Arc::new(Open), page.clone(), Arc::new(Deck::default()));
    registry.enable().await.unwrap();
    base.import(&[], &[]).unwrap();
    base.activate().unwrap();
    let first = registry.find("ws-1", Start::Open).unwrap();
    first.released().await;
    assert_eq!(*lock(&page.heard), [Published::Gone { ws: "ws-1".into(), life: 1 }], "said by its end, since the publisher could not");
    assert!(lock(&registry.0.boards).live.is_empty(), "the workspace can be opened and forgotten again");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_turn_off_waits_for_an_open_recovery_and_then_nothing_holds_the_store() {
    let world = world();
    damaged(&world.base);
    world.registry.enable().await.unwrap();
    world.base.start_empty(5).unwrap();
    let _ = world.registry.ask("ws-1", create("a")).await;
    let disabling = tokio::spawn({
        let registry = world.registry.clone();
        async move { registry.disable().await }
    });
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!disabling.is_finished(), "the recovery is open");
    assert!(world.base.lease().is_ok(), "its move needs the boards on");
    world.base.import(&[], &[]).unwrap();
    world.base.activate().unwrap();
    disabling.await.unwrap();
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
