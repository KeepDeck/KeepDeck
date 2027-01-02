//! The lifecycle machine as a whole, driven by random events with every door
//! simulated — the architect's probe of task-876, kept in the crate.
//!
//! What it holds:
//! - no sequence of events panics `update` or `work`: a panic there ends the
//!   machine's task, and with it every launch and every close until a restart;
//! - «forgotten» only grows; a pane number is never minted twice in one life;
//!   no ask is answered twice; the machine always settles;
//! - with every door answering, every operation ends or is owed: nothing is
//!   left that neither runs nor ends.
//!
//! And the two runs that broke it at 8dadfee7, as scenarios: an operation must
//! not outlive its project.

use keepdeck_fsm::Work as Owe;
use keepdeck_lifecycle::domain::command::{Cmd, Outcome, Owner, Revision, Why};
use keepdeck_lifecycle::domain::dir::Dir;
use keepdeck_lifecycle::domain::doors::CreateError;
use keepdeck_lifecycle::domain::ids::{AskId, AttemptId, CommandId, OpId, PaneId, PermitId, TeamId, ProjectId};
use keepdeck_lifecycle::domain::journal::{checkout_key, Discard, Step};
use keepdeck_lifecycle::domain::machine::queries::close_project_offer;
use keepdeck_lifecycle::domain::machine::snapshot::snapshot;
use keepdeck_lifecycle::domain::machine::{update, work, Effect, Event, Kind, LaunchOwner, LeaseAsk, Load, State, TearPhase, Timer, Warning};
use keepdeck_lifecycle::domain::model::{Answer, Consent, Continuation, Draft, Intent, Landing, Place, Refusal, RestartMode, SessionKey, Site, TreeSource};
use keepdeck_lifecycle::domain::world::{DeckFacts, PaneFacts, ProjectFolder, TeamAtFacts, TeamFacts, ProjectFacts};
use keepdeck_lifecycle_api::SessionId;
use std::cell::RefCell;
use std::collections::{BTreeSet, VecDeque};

use keepdeck_lifecycle::domain::journal::{Birth, CreationPlan, Directory};

fn planned(op: OpId, path: Dir, taken: bool) -> Event {
    let result = if taken {
        Err(keepdeck_lifecycle::domain::doors::ProbeFailure::Taken)
    } else {
        Ok(Box::new(CreationPlan {
            attempt: op.0.to_string(), common: Dir::new("/repo/.git"), common_id: (1, 2), root_id: (1, 1),
            destination: path.clone(), commit: "a".repeat(40), base_ref: None,
        }))
    };
    Event::Probed { op, path, result }
}

fn birth() -> Box<Birth> {
    let checkout = Directory { device: 1, inode: 3, created: None };
    Box::new(Birth { admin: Directory { inode: 4, ..checkout }, checkout, made_directory: true, branch_observation: None, branch_proven: false })
}

thread_local! {
    /// The events of the run under way on this thread, for the report of a
    /// panic.
    static TRACE: RefCell<Vec<Event>> = const { RefCell::new(Vec::new()) };
}

/// A small deterministic generator: a failing seed is replayed exactly.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n.max(1)
    }

    fn chance(&mut self, percent: u64) -> bool {
        self.below(100) < percent
    }

    fn pick<T: Clone>(&mut self, of: &[T]) -> T {
        of[self.below(of.len() as u64) as usize].clone()
    }
}

fn test_project_id(n: u64) -> ProjectId {
    ProjectId(format!("ws-{n}"))
}

fn team(n: u64) -> TeamId {
    TeamId(format!("team-{n}"))
}

fn dir(text: &str) -> Dir {
    Dir::new(text)
}

fn draft() -> Draft {
    Draft(serde_json::json!({"name": "x", "agentType": "claude", "role": "member"}))
}

fn forked() -> Outcome {
    Outcome::Forked { discard: Discard { plugin: "claude".into(), once_started: vec!["/s/tmp".into()], if_never_started: vec!["/s/copy".into()] } }
}

/// How the doors behave in one run.
#[derive(Clone, Copy, Debug)]
struct Doors {
    /// Percent of work that fails.
    fail: u64,
    /// Percent of owner answers that reject.
    reject: u64,
    /// Percent of made-up or stale events mixed in.
    garbage: u64,
}

const QUIET: Doors = Doors { fail: 0, reject: 0, garbage: 0 };
const NOISY: Doors = Doors { fail: 15, reject: 15, garbage: 60 };

/// The machine and everything around it: the handler, the owners in TS, the
/// spawn door and the sessions machine, each simulated.
struct World {
    state: State,
    rng: Rng,
    doors: Doors,
    asks: u64,
    answered: BTreeSet<AskId>,
    refused: Vec<(AskId, Refusal)>,
    /// Results of work on their way back.
    mail: VecDeque<Event>,
    /// Work already handed over: the runtime starts an owed piece once.
    running: Vec<Owe<Effect, Event>>,
    timers: Vec<Event>,
    minted: BTreeSet<PaneId>,
    permits: Vec<PermitId>,
    attempts: Vec<(AttemptId, LaunchOwner, Option<Dir>)>,
    sessions: u64,
    live: Vec<SessionId>,
    answered_cmds: BTreeSet<CommandId>,
    revision: u64,
    teams: Vec<TeamId>,
    /// Operations whose commands the owners do not answer yet.
    hold: BTreeSet<OpId>,
    /// The fork step's hook is slow: its command is not answered yet.
    slow_hook: bool,
    /// The deck's save is on its way: no saved revision is reported yet.
    save_in_flight: bool,
}

impl World {
    fn new(seed: u64, doors: Doors) -> World {
        TRACE.with(|trace| trace.borrow_mut().clear());
        World {
            state: State::start(Vec::new()),
            rng: Rng(seed | 1),
            doors,
            asks: 0,
            answered: BTreeSet::new(),
            refused: Vec::new(),
            mail: VecDeque::new(),
            running: Vec::new(),
            timers: Vec::new(),
            minted: BTreeSet::new(),
            permits: Vec::new(),
            attempts: Vec::new(),
            sessions: 0,
            live: Vec::new(),
            answered_cmds: BTreeSet::new(),
            revision: 0,
            teams: vec![team(1), team(2)],
            hold: BTreeSet::new(),
            slow_hook: false,
            save_in_flight: false,
        }
    }

    fn ask(&mut self) -> AskId {
        self.asks += 1;
        AskId(self.asks)
    }

    /// One event through the machine, its invariants checked, the work the
    /// new state owes started as the runtime starts it.
    fn send(&mut self, event: Event) {
        TRACE.with(|trace| trace.borrow_mut().push(event.clone()));
        let was = self.state.forgotten.clone();
        let next = update(&self.state, event);
        if let Some(state) = next.state {
            self.state = state;
        }
        for effect in next.effects {
            self.effect(effect);
        }
        let is = &self.state.forgotten;
        assert!(was.projects.is_subset(&is.projects) && was.teams.is_subset(&is.teams) && was.panes.is_subset(&is.panes), "«forgotten» shrank");
        let owed: Vec<Owe<Effect, Event>> = work(&self.state).into_iter().collect();
        self.running.retain(|running| owed.contains(running));
        for piece in owed {
            if self.running.contains(&piece) {
                continue;
            }
            match &piece {
                Owe::Run(effect) => self.effect(effect.clone()),
                Owe::After(_, event) => self.timers.push(event.clone()),
            }
            self.running.push(piece);
        }
        let still: Vec<Event> = self.running.iter().filter_map(|piece| if let Owe::After(_, event) = piece { Some(event.clone()) } else { None }).collect();
        self.timers.retain(|timer| still.contains(timer));
    }

    fn effect(&mut self, effect: Effect) {
        let fail = self.rng.chance(self.doors.fail);
        let result = |fail: bool| if fail { Err("no".to_string()) } else { Ok(()) };
        match effect {
            Effect::Answer { ask, answer } => {
                assert!(self.answered.insert(ask), "ask {ask:?} was answered twice");
                match answer {
                    Answer::Accepted { minted, .. } => {
                        for pane in minted.panes {
                            assert!(self.minted.insert(pane), "pane {pane} was minted twice in one life");
                        }
                    }
                    Answer::Leased { permit } => self.permits.push(permit),
                    Answer::Refused { refusal } => self.refused.push((ask, refusal)),
                    _ => {}
                }
            }
            Effect::WriteJournal { op, attempt, .. } => self.mail.push_back(Event::JournalWritten { op, attempt, result: result(fail) }),
            Effect::RemoveJournal { op, attempt, .. } => self.mail.push_back(Event::JournalRemoved { op, attempt, result: result(fail) }),
            Effect::InspectProject { op, check } => {
                use keepdeck_lifecycle::domain::doors::{InspectionError, Observations, Selected};
                let selected = check.paths.into_iter().map(|path| Selected {
                    resolved: path.clone(), path, key: (1, 1), id: "folder".into(),
                    identity: None, git: None, linked: false,
                }).collect();
                let result = if fail { Err(InspectionError::Busy) }
                    else { Ok(Observations { selected, bases: check.bases, ..Default::default() }) };
                self.mail.push_back(Event::ProjectInspected { op, result });
            }
            Effect::Probe { op, path, .. } => {
                let taken = self.rng.chance(20);
                self.mail.push_back(planned(op, path, taken));
            }
            Effect::VerifyCreated { op, .. } => self.mail.push_back(Event::Verified { op, result: result(fail) }),
            Effect::CreateWorktree { op, .. } => self.mail.push_back(Event::Created { op, result: result(fail).map(|_| birth()).map_err(CreateError::Refused) }),
            Effect::ManageWorktree { op, .. } => {
                use keepdeck_lifecycle_api::worktree::{Failure, Status};
                let result = if fail { Err(Failure::Unavailable) } else { Ok(Status::Completed) };
                self.mail.push_back(Event::WorktreeDone { op, result });
            }
            Effect::ReadBranches { op, path, .. } => {
                let result = if fail { Err("no".to_string()) } else { Ok(vec![("kd/x/1".to_string(), "a".repeat(40))]) };
                self.mail.push_back(Event::BranchesRead { op, path, result });
            }
            Effect::Clean { op, attempt, slot, step, .. } => self.mail.push_back(Event::StepDone { attempt, slot, op, step, result: result(fail).map_err(Into::into) }),
            Effect::Stop { session } => {
                if self.live.contains(&session) {
                    self.live.retain(|live| *live != session);
                    self.mail.push_back(Event::SessionEnded { session });
                }
            }
            Effect::Cancel { op, attempts } => {
                // Those whose process exists are awaited; the others never start.
                let mut started = Vec::new();
                for attempt in attempts {
                    let Some(at) = self.attempts.iter().position(|(taken, _, _)| *taken == attempt) else { continue };
                    let (_, owner, dir) = self.attempts.remove(at);
                    if self.rng.chance(50) {
                        started.push(attempt);
                        if self.rng.chance(80) {
                            self.sessions += 1;
                            let session = SessionId(self.sessions);
                            self.live.push(session);
                            self.mail.push_back(Event::SessionAppeared { session, attempt: Some(attempt), owner, dir });
                        } else if self.doors.fail == 0 {
                            // A responsive spawn door eventually reports the
                            // failed opening, even if cancellation raced it.
                            self.mail.push_back(Event::NotStarted { attempt });
                        }
                    }
                }
                self.mail.push_back(Event::Cancelled { op, started });
            }
            Effect::Warn { warning } => assert!(!matches!(warning, Warning::NotSettled { .. }), "the machine did not settle"),
        }
    }

    /// The owners in TS: each command due is answered once, some of them now.
    fn owners(&mut self) {
        for command in snapshot(&self.state).commands {
            if self.answered_cmds.contains(&command.id) || !self.rng.chance(70) {
                continue;
            }
            self.answered_cmds.insert(command.id);
            let outcome = if self.rng.chance(self.doors.reject) {
                Outcome::Rejected { why: Why(serde_json::json!({ "kind": "notTaken", "what": "agent" })) }
            } else {
                self.applied(&command.cmd, command.owner)
            };
            if let Cmd::Fork { .. } = command.cmd {
                self.mail.push_back(Event::HookEnded { op: command.id.op });
            }
            self.mail.push_back(Event::Answered { id: command.id, outcome });
        }
        if self.rng.chance(60) && self.revision > 0 {
            self.mail.push_back(Event::DeckSaved { revision: Revision(self.revision) });
        }
    }

    /// What an owner that carries a command out answers.
    fn applied(&mut self, cmd: &Cmd, owner: Owner) -> Outcome {
        match (cmd, owner) {
            (Cmd::Fork { .. }, _) => forked(),
            (_, Owner::Deck) => {
                self.revision += 1;
                Outcome::Applied { revision: Some(Revision(self.revision)) }
            }
            _ => Outcome::Applied { revision: None },
        }
    }

    fn any_pane(&mut self) -> PaneId {
        let known: Vec<PaneId> = self.state.world.panes.keys().copied().collect();
        if known.is_empty() || self.rng.chance(10) {
            PaneId(self.rng.below(12) + 1)
        } else {
            self.rng.pick(&known)
        }
    }

    fn consent(&mut self) -> Consent {
        let panes: Vec<PaneId> = self.state.world.panes.keys().copied().collect();
        let stops = panes.into_iter().filter(|_| self.rng.chance(80)).collect();
        let tickets = if self.rng.chance(50) { self.state.ops.keys().copied().collect() } else { Vec::new() };
        Consent { stops, tickets, ..Consent::default() }
    }

    fn fresh_team(&mut self) -> TeamId {
        let fresh = team(self.rng.below(9) + 1);
        if !self.teams.contains(&fresh) {
            self.teams.push(fresh.clone());
        }
        fresh
    }

    fn intent(&mut self) -> Intent {
        let project = self.rng.pick(&[test_project_id(1), test_project_id(2)]);
        let t = self.rng.pick(&self.teams.clone());
        let site = match self.rng.below(4) {
            0 => Site::Existing { cwd: dir("/repo") },
            1 => Site::Existing { cwd: dir("/repo/wt/shared") },
            2 => Site::New { place: None, base: None, source: from_root() },
            _ => Site::New { place: Some(Place { path: dir(&format!("/repo/wt/hand-{}", self.rng.below(3))), branch: format!("hand/{}", self.rng.below(3)) }), base: None, source: from_root() },
        };
        let source = SessionKey { agent: "claude".into(), session: format!("s{}", self.rng.below(3)) };
        match self.rng.below(16) {
            0 => Intent::CreateProject { project, name: "w".into(), worktree_base: Some(dir("/repo/wt")), folders: vec!["/repo".into()] },
            1 | 2 => Intent::CreateTeam { project, team: self.fresh_team(), site, draft: draft(), members: vec![draft(); self.rng.below(3) as usize] },
            3 => Intent::Retry { project, team: t },
            4 | 5 => Intent::Seat { project, team: t, member: draft() },
            6 => {
                let how = if self.rng.chance(50) { Continuation::Fork } else { Continuation::Resume };
                let landing = if self.rng.chance(50) { Landing::Team { team: t } } else { Landing::NewTeam { team: self.fresh_team(), site, draft: draft() } };
                Intent::Continue { project, landing, source, how, member: draft() }
            }
            7 => Intent::Relocate { project, pane: self.any_pane(), to: t, role: None },
            8 => Intent::CloseAgent { project, pane: self.any_pane(), consent: self.consent() },
            9 => Intent::Disband { project, team: t, consent: self.consent() },
            10 => Intent::CloseProject { project, consent: self.consent() },
            11 => Intent::Archive { project },
            12 => Intent::Restore { project },
            13 => Intent::Restart {
                project, pane: self.any_pane(), mode: RestartMode::Resume,
                target: keepdeck_lifecycle::domain::machine::start::RestartTarget {
                    instance: "stale".into(), run: keepdeck_lifecycle::domain::model::RunId(OpId(0)), input: 0,
                    slot: keepdeck_lifecycle::domain::machine::start::Slot::Empty, conversation: None, can_resume: false,
                },
            },
            14 => Intent::RemoveUnheld { folder_id: "root".into(), selection: Some("selected".into()), project, path: dir("/repo/wt/orphan"), tag: None, discard: false },
            _ if self.rng.chance(50) => Intent::Suspend { project, pane: self.any_pane() },
            _ => Intent::Resume { project, pane: self.any_pane() },
        }
    }

    /// An event no door would send now: a stale or made-up result.
    fn garbage(&mut self) -> Event {
        let op = OpId(self.rng.below(self.state.next.op.next().0 + 2));
        let path = dir(&format!("/repo/wt/hand-{}", self.rng.below(3)));
        match self.rng.below(13) {
            0 => Event::JournalWritten { op, attempt: self.rng.below(4) as u32, result: Ok(()) },
            1 => Event::JournalRemoved { op, attempt: self.rng.below(4) as u32, result: Ok(()) },
            2 => planned(op, path, self.rng.chance(50)),
            3 => Event::Created { op, result: if self.rng.chance(50) { Ok(birth()) } else { Err(CreateError::Refused("x".into())) } },
            4 => Event::BranchesRead { op, path, result: Ok(vec![]) },
            5 => Event::StepDone { attempt: 0, slot: None, op, step: Step::Stores, result: Ok(()) },
            6 => Event::StepDone { attempt: 0, slot: None, op, step: Step::Checkout { path }, result: Err("x".into()) },
            7 => Event::Cancelled { op, started: vec![AttemptId(self.rng.below(5))] },
            8 => Event::HookEnded { op },
            9 => Event::Answered { id: CommandId { op, index: self.rng.below(4) as u32 }, outcome: Outcome::Applied { revision: None } },
            10 => Event::SessionEnded { session: SessionId(self.rng.below(self.sessions + 2)) },
            11 => Event::NotStarted { attempt: AttemptId(self.rng.below(6)) },
            _ => Event::Timer(match self.rng.below(6) {
                0 => Timer::Retire { op },
                1 => Timer::Leases { op },
                2 => Timer::Registration { op },
                3 => Timer::Permit { permit: PermitId(self.rng.below(6)) },
                4 => Timer::Fork { op },
                _ => Timer::Plan { op },
            }),
        }
    }

    /// The spawn door and the sessions machine: leases, admissions, launches
    /// that start or do not, sessions that end.
    fn launch(&mut self) {
        let project = self.rng.pick(&[test_project_id(1), test_project_id(2)]);
        let pane = self.any_pane();
        let owner = match self.rng.below(3) {
            0 => LaunchOwner::Plugin { plugin: "run".into(), project: project.clone() },
            1 => LaunchOwner::Remote { pane },
            _ => LaunchOwner::Pane { pane },
        };
        let at = match owner {
            LaunchOwner::Remote { .. } => None,
            _ => Some(dir(self.rng.pick(&["/repo", "/repo/wt/shared", "/repo/wt/w-1"]))),
        };
        if self.rng.chance(30) {
            let ask = self.ask();
            let lease = if self.rng.chance(20) { LeaseAsk::Arm { project, dir: dir("/repo/wt/w-1") } } else { LeaseAsk::Launch { project, owner: owner.clone(), dir: at.clone() } };
            self.send(Event::Lease { ask, lease });
        }
        if let Some(permit) = self.permits.pop() {
            if self.rng.chance(25) {
                self.send(Event::Release { permit });
            } else {
                let ask = self.ask();
                let before = self.answered.len();
                let owner = self.state.permits.get(&permit).and_then(|leased| leased.owner.clone()).unwrap_or(owner);
                let at = self.state.permits.get(&permit).and_then(|leased| leased.dir.clone()).or(at);
                let admitted: BTreeSet<AttemptId> = self.state.attempts.keys().copied().collect();
                self.send(Event::Admit { ask, permit, owner: owner.clone(), dir: at.clone() });
                assert_eq!(self.answered.len(), before + 1, "an admission is answered at once");
                let new: Vec<AttemptId> = self.state.attempts.keys().copied().filter(|attempt| !admitted.contains(attempt)).collect();
                for attempt in new {
                    match self.rng.below(4) {
                        0 => self.send(Event::NotStarted { attempt }),
                        1 => self.attempts.push((attempt, owner.clone(), at.clone())),
                        _ => {
                            self.sessions += 1;
                            let session = SessionId(self.sessions);
                            self.live.push(session);
                            self.send(Event::SessionAppeared { session, attempt: Some(attempt), owner: owner.clone(), dir: at.clone() });
                        }
                    }
                }
            }
        }
        if self.rng.chance(10) {
            if let Some(session) = self.live.pop() {
                self.mail.push_back(Event::SessionEnded { session });
            }
        }
    }

    fn deliver(&mut self) {
        if let Some(event) = self.mail.pop_front() {
            self.send(event);
        }
    }

    fn fire(&mut self) {
        if self.timers.is_empty() {
            return;
        }
        let at = self.rng.below(self.timers.len() as u64) as usize;
        let event = self.timers.remove(at);
        self.running.retain(|piece| !matches!(piece, Owe::After(_, timer) if *timer == event));
        self.send(event);
    }

    /// Every door answers, in order, until nothing moves: results delivered,
    /// commands answered — but those of held operations and a slow hook's —
    /// and the deck saved unless its save is on its way. No timer fires.
    fn quiesce(&mut self) {
        for _ in 0..500 {
            let mut moved = false;
            while let Some(event) = self.mail.pop_front() {
                self.send(event);
                moved = true;
            }
            for command in snapshot(&self.state).commands {
                let hook = matches!(command.cmd, Cmd::Fork { .. });
                if self.hold.contains(&command.id.op) || (hook && self.slow_hook) || !self.answered_cmds.insert(command.id) {
                    continue;
                }
                let outcome = self.applied(&command.cmd, command.owner);
                if hook {
                    self.send(Event::HookEnded { op: command.id.op });
                }
                self.send(Event::Answered { id: command.id, outcome });
                if !self.save_in_flight {
                    self.send(Event::DeckSaved { revision: Revision(self.revision) });
                }
                moved = true;
            }
            if !moved {
                return;
            }
        }
        panic!("the doors never came to rest");
    }

    /// The waits of the operations run out, all but a fork's own deadline,
    /// each followed by the doors at rest.
    fn wait_out(&mut self) {
        for _ in 0..8 {
            let due: Vec<Event> = self.timers.iter().filter(|timer| !matches!(timer, Event::Timer(Timer::Fork { .. }))).cloned().collect();
            for timer in due {
                self.timers.retain(|waiting| *waiting != timer);
                self.running.retain(|piece| !matches!(piece, Owe::After(_, event) if *event == timer));
                self.send(timer);
                self.quiesce();
            }
        }
    }

    fn intent_now(&mut self, intent: Intent) -> AskId {
        let ask = self.ask();
        let next = self.state.named.last().map_or(1, |top| top.0 + 1);
        self.send(Event::Assigning { ask, intent, candidates: Vec::new(), numbers: (next..next + 20).collect(), resolved: None });
        ask
    }

    fn refusal(&self, ask: AskId) -> Option<Refusal> {
        self.refused.iter().find(|(refused, _)| *refused == ask).map(|(_, refusal)| refusal.clone())
    }
}

fn root_folder() -> ProjectFolder {
    ProjectFolder {
        id: "root".into(), path: dir("/repo"), identity: None, git_identity: None, session_origins: None, common: Some(dir("/repo/.git")),
    }
}

/// The folder a new worktree is made from, as the disk shows it to a person.
fn from_root() -> TreeSource {
    let checkout = checkout_key(&dir("/repo"), &dir("/repo/.git"), (1, 2), (1, 1));
    TreeSource { instance: "w#1".into(), folder_id: "root".into(), checkout }
}

fn facts(rng: &mut Rng) -> DeckFacts {
    let panes = (1..=4u64)
        .map(|n| PaneFacts { start: None, id: PaneId(n), team: team(1 + n % 2), remote: n == 3, suspended: rng.chance(20) })
        .collect();
    // The project's root team, or — saved as being made — one boot
    // settles with the journal.
    let second = if rng.chance(30) {
        TeamAtFacts::Provisioning { repo: Some(Dir::new("/repo")), base: None, path: dir("/repo/wt/w-2"), branch: None }
    } else {
        TeamAtFacts::Attached { cwd: dir("/repo"), branch: None }
    };
    DeckFacts {
        projects: vec![ProjectFacts {
            folders: vec![root_folder()],
            mark: None,
            id: test_project_id(1),
            name: "w".into(),
            worktree_base: Some(dir("/repo/wt")),
            archived: false,
            archiving: rng.chance(10),
            teams: vec![
                TeamFacts { common: None, id: team(1), at: TeamAtFacts::Attached { cwd: dir("/repo/wt/w-1"), branch: Some("kd/w/1".into()) } },
                TeamFacts { common: None, id: team(2), at: second },
            ],
            panes,
        }],
    }
}

/// One random run: asks, launches, results, owner answers, timers and
/// made-up events, mixed by the seed.
fn run(seed: u64, doors: Doors, load: Load, steps: u32) -> World {
    let mut world = World::new(seed, doors);
    let deck = facts(&mut world.rng);
    let ask = world.ask();
    world.send(Event::Handshake { ask, deck, load, starts: None });
    for _ in 0..steps {
        match world.rng.below(100) {
            0..=24 => {
                let intent = world.intent();
                world.intent_now(intent);
            }
            25..=39 => world.launch(),
            40..=64 => world.deliver(),
            65..=79 => world.owners(),
            80..=86 => world.fire(),
            _ if world.rng.chance(world.doors.garbage) => {
                let event = world.garbage();
                world.send(event);
            }
            _ => world.deliver(),
        }
    }
    world
}

/// A run whose panic names its seed and how far it got.
fn guarded(seed: u64, doors: Doors, load: Load, steps: u32) -> World {
    match std::panic::catch_unwind(|| run(seed, doors, load, steps)) {
        Ok(world) => world,
        Err(panic) => {
            let why = panic.downcast_ref::<String>().cloned().or_else(|| panic.downcast_ref::<&str>().map(|text| text.to_string())).unwrap_or_default();
            let events = TRACE.with(|trace| trace.borrow().len());
            panic!("seed {seed} ({doors:?}, {load:?}) after {events} events: {why}");
        }
    }
}

const SEEDS: u64 = 600;

#[test]
fn no_sequence_of_events_panics_the_machine_and_its_invariants_hold() {
    for seed in 1..=SEEDS {
        let load = if seed % 5 == 0 { Load::Quarantined } else { Load::Loaded };
        guarded(seed, NOISY, load, 400);
    }
}

#[test]
fn with_every_door_answering_every_operation_ends_or_is_owed() {
    let mut stuck = Vec::new();
    for seed in 1..=SEEDS {
        let mut world = guarded(seed, QUIET, Load::Loaded, 250);
        // No more asks: results, owners, saves and timers, until nothing moves.
        for _ in 0..4_000 {
            world.deliver();
            world.owners();
            if world.revision > 0 {
                world.send(Event::DeckSaved { revision: Revision(world.revision) });
            }
            // A session ends behind whatever is on its way: never before it appeared.
            if let Some(session) = world.live.pop() {
                world.mail.push_back(Event::SessionEnded { session });
            }
            for (attempt, _, _) in std::mem::take(&mut world.attempts) {
                world.send(Event::NotStarted { attempt });
            }
            let all_answered = snapshot(&world.state).commands.iter().all(|command| world.answered_cmds.contains(&command.id));
            if world.mail.is_empty() && all_answered {
                // What a timer sets off — a command among it — is met on the
                // next round: the run is over only once nothing is due and no
                // timer waits.
                if world.timers.is_empty() {
                    break;
                }
                world.fire();
            }
        }
        let left: Vec<String> = world.state.ops.iter().filter(|(_, op)| !op.owed).map(|(id, op)| format!("{id} {:?}", op.kind).chars().take(120).collect()).collect();
        if !left.is_empty() {
            stuck.push((seed, left));
        }
    }
    assert!(stuck.is_empty(), "{} of {SEEDS} runs left an operation that neither ended nor is owed; first: {:?}", stuck.len(), stuck.first());
}

/// One project, one team on its own worktree, one pane in it.
fn booted() -> World {
    let mut world = World::new(7, QUIET);
    let deck = DeckFacts {
        projects: vec![ProjectFacts {
            folders: vec![root_folder()],
            mark: None,
            id: test_project_id(1),
            name: "w".into(),
            worktree_base: Some(dir("/repo/wt")),
            archived: false,
            archiving: false,
            teams: vec![TeamFacts { common: None, id: team(1), at: TeamAtFacts::Attached { cwd: dir("/repo/wt/w-1"), branch: Some("kd/w/1".into()) } }],
            panes: vec![PaneFacts { start: None, id: PaneId(1), team: team(1), remote: false, suspended: false }],
        }],
    };
    let ask = world.ask();
    world.send(Event::Handshake { ask, deck, load: Load::Loaded, starts: None });
    world.quiesce();
    world
}

fn close_phase(world: &World) -> Option<TearPhase> {
    world.state.ops.values().find_map(|op| match &op.kind {
        Kind::Teardown(teardown) => Some(teardown.phase),
        _ => None,
    })
}

/// A fork into a new team at the project's root, its team published to
/// the deck and the page's answer one round trip away, when the project's
/// close arrives. The close waits for the fork — it is bringing a pane in —
/// and takes it; the hook's late answer finds the project and lands.
#[test]
fn a_close_that_arrives_while_a_fork_is_making_its_team_waits_for_the_fork() {
    let mut world = booted();
    world.slow_hook = true;
    let source = SessionKey { agent: "claude".into(), session: "s1".into() };
    let landing = Landing::NewTeam { team: team(7), site: Site::Existing { cwd: dir("/repo") }, draft: draft() };
    world.intent_now(Intent::Continue { project: test_project_id(1), landing, source, how: Continuation::Fork, member: draft() });
    // Only the journal's write comes back: the fork's team is published.
    while let Some(event) = world.mail.pop_front() {
        world.send(event);
    }
    // The close offers the fork's pane too: it is landing.
    let offer = close_project_offer(&world.state, &test_project_id(1));
    let fork_pane = world.state.ops.values().find_map(|op| if let Kind::Fork(fork) = &op.kind { Some(fork.pane) } else { None }).expect("the fork");
    assert!(offer.stops.contains(&fork_pane), "{:?}", offer.stops);
    let close = world.intent_now(Intent::CloseProject { project: test_project_id(1), consent: Consent { stops: offer.stops, folders: offer.folders, tickets: offer.creations } });
    assert_eq!(world.refusal(close), None);
    assert_eq!(close_phase(&world), Some(TearPhase::Queued), "the close waits behind the fork");
    world.quiesce();
    world.wait_out();
    assert!(world.state.world.projects.contains_key(&test_project_id(1)), "not gone while the fork is still bringing its pane in");
    // The plugin's hook answers: the conversation was carried. Then the close goes on.
    world.slow_hook = false;
    world.quiesce();
    world.wait_out();
    assert!(!world.state.world.projects.contains_key(&test_project_id(1)), "the close went through");
    let left: Vec<String> = world.state.ops.iter().filter(|(_, op)| !op.owed).map(|(id, op)| format!("{id} {:?}", op.kind)).collect();
    assert!(left.is_empty(), "nothing is left running: {left:?}");
}

/// The person confirms closing a project and, in the close's tail — its
/// rows applied by the deck, the deck's save on its way — asks to remove an
/// orphan worktree of it. The removal is refused: it would outlive the
/// project.
#[test]
fn an_orphan_removal_asked_while_its_project_is_being_closed_is_refused() {
    let mut world = booted();
    world.save_in_flight = true;
    let consent = Consent { stops: world.state.world.panes.keys().copied().collect(), ..Consent::default() };
    world.intent_now(Intent::CloseProject { project: test_project_id(1), consent });
    world.quiesce();
    world.wait_out();
    let asked = world.intent_now(Intent::RemoveUnheld { folder_id: "root".into(), selection: Some("selected".into()), project: test_project_id(1), path: dir("/repo/wt/orphan"), tag: None, discard: false });
    assert_eq!(world.refusal(asked), Some(Refusal::TargetLeaving));
    world.save_in_flight = false;
    world.send(Event::DeckSaved { revision: Revision(world.revision) });
    world.quiesce();
    world.wait_out();
    let left: Vec<String> = world.state.ops.iter().map(|(id, op)| format!("{id} owed={} {:?}", op.owed, op.kind)).collect();
    assert!(left.is_empty(), "an operation is left that will never end: {left:?}");
}
