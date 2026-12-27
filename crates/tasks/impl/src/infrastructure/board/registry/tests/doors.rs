//! The app's doors to the boards (`board::doors`) on a real temporary base:
//! an intent's answer in codes, and the reads answered with their life,
//! state version and the store's revision — a search asking the store again
//! while too few of its hits match the filters.

use super::*;
use crate::domain::create::CopyPlan;
use crate::domain::machine::{BoardRefusal, Op, Refusal};
use crate::domain::matches::Matches;
use crate::domain::mentions::Mention;
use crate::domain::model::TaskStatus;
use crate::domain::read::{Candidates, Filters, Mark, Pick, Plan, PlannedAct, ReadRefusal, Scope};
use crate::domain::refusal::TaskRefusal;
use crate::domain::support::{impl1, roster, stranger};
use crate::infrastructure::board::doors::{AgentAnswer, AgentRead, Asked, NotRead, PageAnswer, PageRead, TaskSearch};

/// The op to make a task titled `title` on `team`.
fn make(team: &str, title: &str, uid: &str) -> Op {
    Op::Create { task: NewTask { team_id: Some(team.into()), title: title.into(), ..NewTask::default() }, uid: uid.into(), blocks: None }
}

/// Holds the store's lock while a write is in it, until told to let go: at
/// the first of the fence's questions about it, which are asked in the lock.
struct Holding {
    inside: std::sync::mpsc::Sender<()>,
    go: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
}

impl Fence for Holding {
    fn admits(&self, _: &str, _: Option<&str>) -> bool {
        if let Some(go) = lock(&self.go).take() {
            self.inside.send(()).unwrap();
            go.recv().unwrap();
        }
        true
    }
}

async fn intend(registry: &Registry, closing: bool, op: Op) -> Asked {
    registry.intend("ws-1", Intent { actor: Actor::User, closing, roster: vec![], op, guard: None, at: 5_000 }).await
}

async fn read(registry: &Registry, actor: &Actor, ask: AgentRead) -> Result<(u64, Option<i64>, AgentAnswer), NotRead> {
    registry.agent_read("ws-1", false, actor, &roster(), &ask).await.map(|read| (read.life, read.rev, read.answer))
}

#[tokio::test(flavor = "multi_thread")]
async fn lists_default_to_the_callers_team_and_can_include_the_whole_project() {
    let world = world();
    on(&world).await;
    let Asked::Applied { .. } = intend(&world.registry, false, make("team-1", "a", "uid-a")).await else { panic!("made") };
    let list = AgentRead::List { filters: Filters::default(), scope: None };
    let own = |actor: Actor| {
        let (registry, list) = (world.registry.clone(), list.clone());
        async move { registry.agent_read("ws-1", false, &actor, &roster(), &list).await.map(|read| read.answer) }
    };
    assert!(matches!(own(impl1()).await, Ok(AgentAnswer::List { tasks, cursor: Some(_) }) if tasks.len() == 1), "its own team's");
    assert!(matches!(own(stranger()).await, Ok(AgentAnswer::List { tasks, cursor: Some(_) }) if tasks.is_empty()), "another team's agent sees none of them");
    let project = AgentRead::List { filters: Filters::default(), scope: Some(Scope::Project) };
    let Ok((_, Some(1), AgentAnswer::List { tasks, cursor: Some(cursor) })) = read(&world.registry, &stranger(), project).await else { panic!("project list") };
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0].team_id.as_deref(), Some("team-1"));
    let since = AgentRead::Since { mark: Mark::Rev(0), scope: Some(Scope::Project) };
    let Ok((_, Some(1), AgentAnswer::Since { tasks, cursor: next })) = read(&world.registry, &stranger(), since).await else { panic!("project changes") };
    assert_eq!(tasks.len(), 1);
    assert_eq!(next.as_ref(), Some(&cursor), "list and since agree at the same revision");
    let Asked::Applied { .. } = intend(&world.registry, false, make("team-1", "b", "uid-b")).await else { panic!("made") };
    let resume = serde_json::from_value(serde_json::json!({ "kind": "since", "mark": { "kind": "cursor", "value": cursor }, "scope": "project" })).unwrap();
    let Ok((_, Some(2), AgentAnswer::Since { tasks, cursor: Some(next) })) = read(&world.registry, &stranger(), resume).await else { panic!("resume") };
    assert_eq!(tasks.iter().map(|task| task.row.id.as_str()).collect::<Vec<_>>(), ["task-2"]);
    assert_ne!(cursor, next);
    let wrong = AgentRead::Since { mark: Mark::Cursor(next), scope: None };
    assert_eq!(read(&world.registry, &stranger(), wrong).await, Err(NotRead::Read(ReadRefusal::CursorMismatch)));
    let missing = crate::domain::support::agent("impl-1", false, "team-9");
    let refusal = NotRead::Board(Unread::Refused(BoardRefusal::UnknownTeam { team: "team-9".into() }));
    assert_eq!(own(missing.clone()).await.unwrap_err(), refusal);
    let search = TaskSearch { query: "a".into(), filters: Filters::default(), limit: 1 };
    assert_eq!(world.registry.search_tasks("ws-1", false, &missing, &roster(), &search).await.unwrap_err(), refusal);
    // The person has no team of its own.
    assert_eq!(own(Actor::User).await, Err(NotRead::Read(TaskRefusal::NoTeamNamed.into())));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_intent_is_answered_in_codes_and_a_read_with_its_life_and_the_store_s_revision() {
    let world = world();
    assert_eq!(intend(&world.registry, false, make("team-1", "a", "uid-a")).await, Asked::Off);
    on(&world).await;
    let list = AgentRead::List { filters: Filters::default(), scope: None };
    assert_eq!(read(&world.registry, &impl1(), list.clone()).await, Ok((1, None, AgentAnswer::List { tasks: vec![], cursor: None })), "no row of it yet: no revision");

    let Asked::Applied { store_rev, tasks, unsaved: None, .. } = intend(&world.registry, false, make("team-1", "a", "uid-a")).await else { panic!("saved") };
    assert_eq!((store_rev, tasks[0].task.id.as_str(), tasks[0].changed.as_slice()), (1, "task-1", [].as_slice()));
    let Ok((1, Some(1), AgentAnswer::Get { task })) = read(&world.registry, &impl1(), AgentRead::Get { id: "task-1".into() }).await else { panic!("read") };
    assert_eq!(task.title, "a");
    let since = |rev| AgentRead::Since { mark: Mark::Rev(rev), scope: None };
    let Ok((_, _, AgentAnswer::Since { tasks, .. })) = read(&world.registry, &impl1(), since(1)).await else { panic!("since") };
    assert!(tasks.is_empty(), "nothing after the revision the answer gave");
    let Ok((_, _, AgentAnswer::Since { tasks, .. })) = read(&world.registry, &impl1(), since(0)).await else { panic!("since") };
    assert_eq!((tasks.len(), tasks[0].changed.new), (1, true));
    let ahead = read(&world.registry, &impl1(), since(5)).await;
    assert_eq!(ahead, Err(NotRead::Read(ReadRefusal::MarkAhead { mark: 5, count: 1 })), "measured against the store's count");

    let unknown = Op::Change { parent_assignment_v: None, old_parent_assignment_v: None, expected_blockers: None, id: "task-9".into(), changes: vec![], expected_assignment_v: Some(0), expected_parent: None };
    assert_eq!(intend(&world.registry, false, unknown).await, Asked::Refused { refusal: Refusal::Board(BoardRefusal::UnknownTask { id: "task-9".into() }) });
    let closing = intend(&world.registry, true, make("team-1", "b", "uid-b")).await;
    assert_eq!(closing, Asked::Refused { refusal: Refusal::Board(BoardRefusal::Closing) });
    let theirs = read(&world.registry, &stranger(), AgentRead::Get { id: "task-1".into() }).await;
    assert!(matches!(theirs, Ok((_, _, AgentAnswer::Get { task })) if task.team_id.as_deref() == Some("team-1") && !task.issuable));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_intent_is_asked_as_whom_it_names_and_a_read_gives_its_state_version_and_the_store_s_revision() {
    use crate::domain::change::TaskChange;
    use crate::domain::model::{TaskField, TaskPriority};
    let world = world();
    on(&world).await;
    let roster = vec!["lead".to_string(), "impl-1".to_string()];
    let ask = |actor: Actor, changes: Vec<TaskChange>, version: u32| {
        let (registry, roster) = (world.registry.clone(), roster.clone());
        let op = Op::Change { parent_assignment_v: None, old_parent_assignment_v: None, expected_blockers: None, id: "task-1".into(), changes, expected_assignment_v: Some(version), expected_parent: None };
        async move { registry.intend("ws-1", Intent { actor, closing: false, roster, op, guard: None, at: 9_000 }).await }
    };
    let intent = Intent { actor: Actor::User, closing: false, roster: roster.clone(), op: make("team-1", "a", "uid-a"), guard: None, at: 7_000 };
    let Asked::Applied { tasks, .. } = world.registry.intend("ws-1", intent).await else { panic!("made") };
    assert_eq!(tasks[0].task.created, 7_000, "made at the time it was asked at");
    let priority = |to| TaskChange::Priority { to };
    assert_eq!(ask(stranger(), vec![priority(TaskPriority::High)], 0).await, Asked::Refused { refusal: Refusal::Task(TaskRefusal::NotOnTeam) }, "asked as the one it names");
    let off_roster = TaskChange::Assign { assignee: Some("impl-9".into()) };
    assert_eq!(ask(Actor::User, vec![off_roster], 0).await, Asked::Refused { refusal: Refusal::Task(TaskRefusal::AssigneeNotOnTeam { assignee: "impl-9".into() }) });
    let on_roster = TaskChange::Assign { assignee: Some("impl-1".into()) };
    let Asked::Applied { tasks, .. } = ask(Actor::User, vec![on_roster], 0).await else { panic!("the roster it was asked with") };
    let Asked::Applied { tasks, .. } = ask(Actor::User, vec![priority(TaskPriority::High)], tasks[0].task.assignment_v).await else { panic!("changed") };
    assert_eq!(tasks[0].changed, [TaskField::Priority], "what it changed of the task");
    let version = || instance(&world.registry, "ws-1").asks.machine().state().borrow().version;
    let before = version();
    let read = world.registry.agent_read("ws-1", false, &impl1(), &roster, &AgentRead::List { filters: Filters::default(), scope: None }).await.unwrap();
    assert!(read.version > 0 && before <= read.version && read.version <= version(), "the state version it was read at: {}", read.version);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_read_gives_the_store_s_revision_of_the_board_never_the_board_s_own() {
    let (_dir, base, _) = base();
    let (inside, entered) = std::sync::mpsc::channel();
    let (go, wait) = std::sync::mpsc::channel();
    let fence = Arc::new(Holding { inside, go: Mutex::new(Some(wait)) });
    let registry = Registry::new(base.clone(), "run-1", fence, hub_of(Arc::new(Page::default())), Arc::new(Deck::default()));
    registry.enable().await.unwrap();
    let spawn = |title: &'static str| {
        let registry = registry.clone();
        tokio::spawn(async move { intend(&registry, false, make("team-1", title, &format!("uid-{title}"))).await })
    };
    // The first write held in the store; two more taken behind it go in one
    // write after it.
    let first = spawn("a");
    tokio::task::block_in_place(|| entered.recv()).unwrap();
    let (second, third) = (spawn("b"), spawn("c"));
    let board = instance(&registry, "ws-1");
    board.asks.machine().state().wait_for(|at| matches!(&at.value.stage, Stage::Ready(held) if held.rev == 3)).await.unwrap();
    go.send(()).unwrap();
    for asked in [first, second, third] {
        assert!(matches!(asked.await.unwrap(), Asked::Applied { unsaved: None, .. }));
    }
    let read = registry.agent_read("ws-1", false, &impl1(), &roster(), &AgentRead::List { filters: Filters::default(), scope: None }).await.unwrap();
    let held = instance(&registry, "ws-1").asks.machine().state().borrow().value.met(false).map(|held| (held.rev, held.confirmed.store_rev)).unwrap();
    assert_eq!(held, (3, 2), "three changes, two writes");
    assert_eq!(read.rev, Some(2), "what `since` counts in");
    assert!(matches!(read.answer, AgentAnswer::List { cursor: Some(cursor), .. } if cursor.starts_with("board/2/team:team-1/")));
    let since = registry.agent_read("ws-1", false, &impl1(), &roster(), &AgentRead::Since { mark: Mark::Rev(3), scope: None }).await;
    assert_eq!(since, Err(NotRead::Read(ReadRefusal::MarkAhead { mark: 3, count: 2 })), "a mark is measured against the store's count");
}

/// The first write is held so a release and another team's creation share
/// the next write. The release leaves no target team to identify its writer.
#[tokio::test(flavor = "multi_thread")]
async fn a_team_leaving_before_commit_cannot_release_work_but_the_other_writer_lands_once() {
    use crate::domain::support::{agent, lead};

    struct Gate {
        entered: tokio::sync::mpsc::UnboundedSender<()>,
        proceed: Mutex<std::sync::mpsc::Receiver<bool>>,
    }
    impl Fence for Gate {
        fn admits(&self, _: &str, team: Option<&str>) -> bool {
            if team != Some("team-1") {
                return true;
            }
            self.entered.send(()).unwrap();
            lock(&self.proceed).recv().unwrap()
        }
    }

    let (_dir, base, _) = base();
    let (entered, mut gate) = tokio::sync::mpsc::unbounded_channel();
    let (allow, proceed) = std::sync::mpsc::channel();
    let fence = Arc::new(Gate { entered, proceed: Mutex::new(proceed) });
    let deck = Arc::new(Deck::default());
    let registry = Registry::new(base.clone(), "run", fence, hub_of(Arc::new(Page::default())), deck.clone());
    registry.enable().await.unwrap();
    let submit = |actor, op| {
        let registry = registry.clone();
        tokio::spawn(async move { registry.intend("ws-1", Intent { actor, closing: false, roster: roster(), op, guard: None, at: 5_000 }).await })
    };
    let first = submit(Actor::User, make("team-1", "First", "uid-a"));
    gate.recv().await.unwrap();
    let mut states = instance(&registry, "ws-1").asks.machine().state();
    allow.send(true).unwrap();
    assert!(matches!(first.await.unwrap(), Asked::Applied { store_rev: 1, .. }));

    // Hold a second unrelated write while the release and the new task queue.
    let pending = submit(Actor::User, Op::Change {
        id: "task-1".into(), changes: vec![crate::domain::change::TaskChange::Comment { body: "before".into() }],
        expected_assignment_v: Some(0), expected_parent: None, expected_blockers: None,
        parent_assignment_v: None, old_parent_assignment_v: None,
    });
    gate.recv().await.unwrap();
    let release = submit(lead(), Op::ReleaseTeam { id: "task-1".into(), expected_assignment_v: 0 });
    let other = submit(agent("lead", true, "team-2"), make("team-2", "Second", "uid-b"));
    states.wait_for(|at| matches!(&at.value.stage, Stage::Ready(held) if held.rev == 4)).await.unwrap();
    let list = AgentRead::List { filters: Filters::default(), scope: None };
    let snapshot = read(&registry, &impl1(), list).await;
    allow.send(true).unwrap();
    assert!(matches!(snapshot, Ok((_, None, AgentAnswer::List { tasks, cursor: None })) if tasks.is_empty()),
        "a provisional departure must not be resumable if the write is rejected");
    assert!(matches!(pending.await.unwrap(), Asked::Applied { store_rev: 2, .. }));

    // Team 1 now appears only in the writers of the frozen batch.
    tokio::time::timeout(Duration::from_secs(5), gate.recv()).await.expect("the writer was checked").unwrap();
    let active = Some(BTreeSet::from(["team-1".into(), "team-2".into()]));
    deck.set("ws-1", WorkspaceFacts { teams: active, leaving: BTreeSet::from(["team-1".into()]), forgotten: false });
    states.wait_for(|at| at.value.facts.leaving.contains("team-1")).await.unwrap();
    allow.send(false).unwrap();
    deck.set("ws-1", WorkspaceFacts { teams: Some(BTreeSet::from(["team-2".into()])), leaving: BTreeSet::new(), forgotten: false });
    assert!(matches!(release.await.unwrap(), Asked::Refused { .. }));
    assert!(matches!(other.await.unwrap(), Asked::Applied { store_rev: 3, unsaved: None, .. }));

    let stored = base.with_store(|store| store.load_workspace("ws-1")).unwrap().unwrap();
    assert_eq!((stored.rev, stored.next_id, stored.tasks.len()), (3, 3, 2));
    let released = &stored.tasks[0];
    assert_eq!((released.team_id.as_deref(), released.assignment_v, released.log.len()), (None, 1, 1));
    assert_eq!(released.log[0].author_kind.as_deref(), Some("system"));
    assert_eq!(released.log[0].at, states.borrow().value.facts.observed_at);
    assert_eq!((stored.tasks[1].uid.as_str(), stored.tasks[1].author_team_id.as_deref()), ("uid-b", Some("team-2")));
    let loaded = crate::infrastructure::board::wire::loaded(stored).unwrap();
    let live = states.borrow();
    let Stage::Ready(held) = &live.value.stage else { panic!("saved") };
    assert_eq!(held.confirmed.landings["uid-a"].team_changes, [0]);
    assert_eq!(loaded.landings, held.confirmed.landings, "departures remain visible to since after reload");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_search_ends_once_the_store_has_no_more_and_keeps_at_most_its_limit() {
    let world = world();
    on(&world).await;
    for n in 0..3 {
        assert!(matches!(intend(&world.registry, false, make("team-2", &format!("beta {n}"), &format!("uid-b{n}"))).await, Asked::Applied { .. }));
        assert!(matches!(intend(&world.registry, false, make("team-1", &format!("gamma {n}"), &format!("uid-g{n}"))).await, Asked::Applied { .. }));
    }
    // Fewer hits than asked for, all assigned to the other team.
    let beta = TaskSearch { query: "beta".into(), filters: Filters::default(), limit: 5 };
    let found = tokio::time::timeout(Duration::from_secs(5), world.registry.search_tasks("ws-1", false, &impl1(), &roster(), &beta)).await.expect("answered");
    let hits = found.unwrap().answer;
    assert_eq!(hits.len(), 3);
    assert!(hits.iter().all(|hit| hit.row.team_id.as_deref() == Some("team-2")));
    let gamma = TaskSearch { query: "gamma".into(), filters: Filters::default(), limit: 2 };
    assert_eq!(world.registry.search_tasks("ws-1", false, &impl1(), &roster(), &gamma).await.unwrap().answer.len(), 2, "at most its limit");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_person_s_search_finds_every_team_s_tasks_and_says_when_the_store_had_more() {
    use crate::domain::change::TaskChange;
    let world = world();
    let search = |query: &'static str, documents| {
        let registry = world.registry.clone();
        async move { registry.person_search("ws-1", query, documents).await }
    };
    assert_eq!(search("alpha", 10).await.unwrap_err(), NotRead::Board(Unread::Off));
    on(&world).await;
    assert_eq!(search("alpha", 10).await.unwrap().answer, Matches { hits: vec![], more: false, next: None }, "a board with nothing saved");
    for (team, title) in [("team-1", "alpha 2"), ("team-2", "alpha two"), ("team-2", "beta")] {
        assert!(matches!(intend(&world.registry, false, make(team, title, &format!("uid-{title}"))).await, Asked::Applied { unsaved: None, .. }));
    }
    let cancel = Op::Change {
            parent_assignment_v: None, old_parent_assignment_v: None, expected_blockers: None,
        id: "task-2".into(),
        changes: vec![TaskChange::Status { to: TaskStatus::Cancelled }],
        expected_assignment_v: Some(0),
        expected_parent: None,
    };
    assert!(matches!(intend(&world.registry, false, cancel).await, Asked::Applied { unsaved: None, .. }));
    let ids = |found: &Matches| found.hits.iter().map(|hit| hit.id.clone()).collect::<BTreeSet<_>>();
    let both = search("alpha", 2).await.unwrap();
    assert_eq!((ids(&both.answer), both.answer.more), (BTreeSet::from(["task-1".to_string(), "task-2".to_string()]), false), "another team's and the closed one");
    assert_eq!((both.life, both.rev), (1, Some(4)));
    let best = search("alpha", 1).await.unwrap().answer;
    assert_eq!((best.hits.len(), best.more), (1, true));
    // A number is a task to a person, and a word to an agent.
    let numbered = search("2", 10).await.unwrap().answer.hits;
    assert_eq!(numbered.iter().map(|hit| (hit.id.as_str(), hit.number)).collect::<Vec<_>>(), [("task-2", true), ("task-1", false)]);
    let word = TaskSearch { query: "3".into(), filters: Filters::default(), limit: 5 };
    assert!(world.registry.search_tasks("ws-1", false, &impl1(), &roster(), &word).await.unwrap().answer.is_empty());
}

#[test]
fn the_store_off_is_the_boards_off_to_a_read() {
    assert_eq!(NotRead::from(crate::infrastructure::store::StoreError::Off), NotRead::Board(Unread::Off));
    let busy = crate::infrastructure::store::StoreError::Busy;
    assert_eq!(NotRead::from(busy.clone()), NotRead::Store(busy));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_search_fetches_more_until_it_has_enough_matching_tasks() {
    let world = world();
    on(&world).await;
    // Nine higher-ranked matches fail the label filter, more than the first page.
    for n in 0..9 {
        let asked = intend(&world.registry, false, make("team-2", &format!("alpha alpha alpha {n}"), &format!("uid-b{n}"))).await;
        assert!(matches!(asked, Asked::Applied { unsaved: None, .. }), "{asked:?}");
    }
    for n in 0..2 {
        let task = NewTask {
            team_id: Some("team-1".into()),
            title: format!("alpha {n}"),
            labels: Some(vec!["docs".into()]),
            ..NewTask::default()
        };
        let asked = intend(&world.registry, false, Op::Create { task, uid: format!("uid-a{n}"), blocks: None }).await;
        assert!(matches!(asked, Asked::Applied { unsaved: None, .. }), "{asked:?}");
    }
    let search = TaskSearch { query: "alpha".into(), filters: Filters { label: Some("docs".into()), ..Filters::default() }, limit: 2 };
    let (agent, roster) = (impl1(), roster());
    let searching = world.registry.search_tasks("ws-1", false, &agent, &roster, &search);
    let found = tokio::time::timeout(Duration::from_secs(5), searching).await.expect("answered").unwrap();
    let ids: BTreeSet<String> = found.answer.iter().map(|hit| hit.row.id.clone()).collect();
    assert_eq!(ids, BTreeSet::from(["task-10".to_string(), "task-11".to_string()]), "matching tasks, however far down the store ranks them");
    assert_eq!((found.life, found.rev), (1, Some(11)));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_page_reads_the_task_it_has_open_with_the_life_and_version_it_was_read_at() {
    let world = world();
    let page = |id: &str, ask| {
        let (registry, id) = (world.registry.clone(), id.to_string());
        async move { registry.page_read("ws-1", &id, ask).await }
    };
    assert_eq!(page("task-1", PageRead::Details).await, Err(NotRead::Board(Unread::Off)));
    on(&world).await;
    intend(&world.registry, false, make("team-1", "a", "uid-a")).await;
    let details = page("task-1", PageRead::Details).await.unwrap();
    let PageAnswer::Details { task } = &details.answer else { panic!("details") };
    assert_eq!((details.life, task.uid.as_str()), (1, "uid-a"), "followed by its uid");
    let Ok(PageAnswer::Links { links }) = page("task-1", PageRead::Links).await.map(|read| read.answer) else { panic!("links") };
    assert!(!links.can_add_dependant, "no other task to wait on it");
    let candidates = page("task-1", PageRead::Candidates { pick: Pick::Parents }).await.map(|read| read.answer);
    assert_eq!(candidates, Ok(PageAnswer::Candidates { candidates: Candidates { offered: vec![], refused: vec![] } }));
    let old = serde_json::from_value(serde_json::json!({ "kind": "plan", "act": "transfer" })).unwrap();
    assert_eq!(page("task-1", old).await, Err(NotRead::Read(TaskRefusal::TransferReplaced.into())));
    let plan = page("task-1", PageRead::Plan { act: PlannedAct::Copy }).await.map(|read| read.answer);
    assert_eq!(plan, Ok(PageAnswer::Plan { plan: Plan::Copy(CopyPlan { lands: TaskStatus::Todo, epic: None, leaves_epic: None }) }));
    intend(&world.registry, false, make("team-2", "after task-1", "uid-b")).await;
    let mentions = page("task-1", PageRead::Mentions).await.unwrap();
    let naming = Mention { uid: "uid-b".into(), at: 5_000, title: true, places: vec![] };
    assert_eq!((mentions.life, mentions.rev, mentions.answer), (1, Some(2), PageAnswer::Mentions { mentions: vec![naming] }));
    assert!(mentions.version > details.version, "of the board as it is now");
    assert_eq!(page("task-9", PageRead::Details).await, Err(NotRead::Read(ReadRefusal::UnknownTask { id: "task-9".into() })));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_page_reads_what_a_task_not_made_yet_could_wait_on_under_the_epic_picked() {
    let world = world();
    assert_eq!(world.registry.new_blockers("ws-1", None).await, Err(NotRead::Board(Unread::Off)));
    on(&world).await;
    let epic = NewTask { team_id: Some("team-1".into()), title: "epic".into(), kind: Some("epic".into()), ..NewTask::default() };
    intend(&world.registry, false, Op::Create { task: epic, uid: "uid-a".into(), blocks: None }).await;
    intend(&world.registry, false, make("team-2", "b", "uid-b")).await;
    let offered = |epic: Option<&'static str>| {
        let registry = world.registry.clone();
        async move { registry.new_blockers("ws-1", epic).await.map(|read| (read.life, read.answer)) }
    };
    assert_eq!(offered(None).await, Ok((1, vec!["task-1".to_string(), "task-2".to_string()])));
    assert_eq!(offered(Some("task-1")).await, Ok((1, vec!["task-2".to_string()])));
}
