//! The machine's rules, on plain `update` and `work` — no runtime. A `Sim`
//! plays the world: it hands the machine the events its effects and owners
//! would send, one step at a time or all of them until nothing is owed.

use super::snapshot::{snapshot, Due, Operations, PanePhase, Snapshot, TeamGates, TeamPhase, ProjectPhase};
use super::*;
use crate::domain::doors::{CleanError, CreateError};
use crate::domain::command::{Cmd, Outcome, Revision, Why};
use crate::domain::journal::{CloseGitFailure, CloseGitReason, Discard, Entry, Step, Target, Work};
use crate::domain::model::{self, Answer, CloseAction, Consent, Continuation, Draft, Folder, Intent, Landing, Place, Refusal, RestartMode, SessionKey, Site};
use crate::domain::world::{DeckFacts, PaneFacts, TeamAt, TeamAtFacts, TeamFacts, ProjectFacts};
use keepdeck_fsm::Work as Owe;
use serde_json::json;
use std::collections::BTreeMap;

use crate::domain::journal::{Birth, CreationPlan, Directory};

fn planned(op: OpId, path: Dir, taken: bool) -> Event {
    let result = if taken {
        Err(crate::domain::doors::ProbeFailure::Taken)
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
    Box::new(Birth { admin: Directory { inode: 4, ..checkout }, checkout, made_directory: true, branch_proven: true, branch_observation: Some(BRANCH_OBSERVATION.into()) })
}

/// What the native door finds where [`birth`] made a worktree.
fn registered() -> crate::domain::doors::LinkedKey {
    crate::domain::doors::LinkedKey { checkout: "1:3".into(), admin: "1:4".into() }
}

pub(super) fn owned(n: u64) -> crate::domain::journal::Receipt {
    let path = Dir::new(&format!("/wt/kd-app-{n}"));
    let op = OpId(1000 + n);
    let Event::Probed { result: Ok(plan), .. } = planned(op, path.clone(), false) else { unreachable!() };
    crate::domain::journal::Receipt {
        op, project: test_project_id(), team: team(&n.to_string()),
        ticket: Ticket { repo: Dir::new("/repo"), path, branch: format!("kd/app/{n}"), plan: Some(plan), birth: Some(birth()), base: None, issue: None },
    }
}

fn test_project_id() -> ProjectId {
    ProjectId("ws-a".into())
}

/// What is held against the project's first folder.
fn held_in(state: &State, project: &ProjectId) -> crate::domain::places::Held {
    super::create::held_except(state, state.world.projects.get(project).and_then(|project_record| project_record.folders.first()), None)
}

/// A folder attached before its identity was saved.
fn plain(id: &str, path: &str, common: Option<&str>) -> crate::domain::world::ProjectFolder {
    crate::domain::world::ProjectFolder {
        id: id.into(), path: Dir::new(path), identity: None, git_identity: None, session_origins: None, common: common.map(Dir::new),
    }
}

/// The fixture's folder chosen for a new worktree, as `planned` finds it.
fn from_root() -> model::TreeSource {
    let checkout = crate::domain::journal::checkout_key(&Dir::new("/repo"), &Dir::new("/repo/.git"), (1, 2), (1, 1));
    model::TreeSource { instance: "ws-a#1".into(), folder_id: "root".into(), checkout }
}

/// The fixture's folder as a team's place, by its path.
fn in_root() -> Site {
    Site::Existing { cwd: Dir::new("/repo") }
}

fn team(name: &str) -> TeamId {
    TeamId(format!("team-{name}"))
}

/// An agent's draft. The lifecycle never reads one, and the core names no
/// CLI: its agent is a neutral one.
fn draft() -> Draft {
    Draft(json!({ "agentType": "cli-a" }))
}

/// An owner's refusal of `kind`, as the machine carries it: opaque.
fn why(kind: &str) -> Why {
    Why(json!({ "kind": kind }))
}

fn stale_restart() -> start::RestartTarget {
    start::RestartTarget { instance: "stale".into(), run: RunId(OpId(0)), input: 0, slot: Slot::Empty, conversation: None, can_resume: false }
}

fn pane_facts(n: u64, team_name: &str) -> PaneFacts {
    PaneFacts { start: None, id: PaneId(n), team: team(team_name), remote: false, suspended: false }
}

/// One project "app" on /repo, worktrees in /wt: team-1 in its own worktree
/// with panes 1 and 2, team-r in the root with pane 3.
fn deck() -> DeckFacts {
    DeckFacts {
        projects: vec![ProjectFacts {
            folders: vec![plain("root", "/repo", None)],
            mark: None,
            id: test_project_id(),
            name: "app".into(),
            worktree_base: Some(Dir::new("/wt")),
            archived: false,
            archiving: false,
            teams: vec![
                TeamFacts { common: None, id: team("1"), at: TeamAtFacts::Attached { cwd: Dir::new("/wt/kd-app-1"), branch: Some("kd/app/1".into()) } },
                TeamFacts { common: None, id: team("r"), at: TeamAtFacts::Attached { cwd: Dir::new("/repo"), branch: None } },
            ],
            panes: vec![pane_facts(1, "1"), pane_facts(2, "1"), pane_facts(3, "r")],
        }],
    }
}

fn consent_for_team_1() -> Consent {
    Consent {
        folders: vec![Folder { repo: Dir::new("/repo"), path: Dir::new("/wt/kd-app-1"), branch: Some("kd/app/1".into()), stays: false }],
        ..Consent::default()
    }
}

/// The project's folder as the page's facts show it.
fn root_of<'a>(facts: &'a mut StartFacts, project: &ProjectId) -> &'a mut start::StartFolder {
    facts.projects.get_mut(project).unwrap().folders.get_mut("root").unwrap()
}

fn starts_at(id: &str, path: &str) -> BTreeMap<String, start::StartFolder> {
    BTreeMap::from([(id.into(), start::StartFolder { cwd: path.into(), assigned_at: Revision(0) })])
}

// Git supplies the tip and the identity of its reflog as one opaque observation.
const BRANCH_OBSERVATION: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa:1:101:1:203:256:1700000000:123456789:1700000000:123456789";

struct Sim {
    state: State,
    log: Vec<Effect>,
    asks: u64,
    revision: u64,
    sessions: u64,
    /// The journal on disk.
    disk: BTreeMap<OpId, Entry>,
    /// Every cleanup step the world carried out, and every command an owner did.
    cleaned: Vec<Clean>,
    carried: Vec<Cmd>,
    /// While set, no removal of an entry from the journal lands.
    keep_entries: bool,
}

impl Sim {
    fn new(journal: Vec<Entry>) -> Sim {
        let disk = journal.iter().map(|entry| (entry.op, entry.clone())).collect();
        Sim { state: State::start(journal), log: Vec::new(), asks: 0, revision: 0, sessions: 0, disk, cleaned: Vec::new(), carried: Vec::new(), keep_entries: false }
    }

    fn booted_with(deck: DeckFacts, journal: Vec<Entry>) -> Sim {
        let mut sim = Sim::new(journal);
        sim.state.receipts.push(owned(1));
        let ask = sim.next_ask();
        sim.send(Event::Handshake { ask, deck, load: Load::Loaded , starts: None });
        sim
    }

    fn booted() -> Sim {
        let mut sim = Sim::booted_with(deck(), Vec::new());
        sim.drive();
        sim.log.clear();
        sim
    }

    /// One more folder of the project, in World and on the page alike.
    fn attach(&mut self, project: ProjectId, id: &str, path: &str) {
        self.state.world.projects.get_mut(&project).unwrap().folders.push(plain(id, path, None));
        self.facts(|facts| {
            let at = start::StartFolder { cwd: path.into(), assigned_at: Revision(0) };
            facts.projects.get_mut(&project).unwrap().folders.insert(id.into(), at);
        });
    }

    fn next_ask(&mut self) -> AskId {
        self.asks += 1;
        AskId(self.asks)
    }

    /// What the machine had the log say, in order.
    fn warnings(&self) -> Vec<Warning> {
        self.log
            .iter()
            .filter_map(|effect| match effect {
                Effect::Warn { warning } => Some(warning.clone()),
                _ => None,
            })
            .collect()
    }

    fn send(&mut self, event: Event) {
        let next = update(&self.state, event);
        if let Some(state) = next.state {
            self.state = state;
        }
        self.log.extend(next.effects);
    }

    fn restart_request(&self, pane: PaneId, mode: RestartMode) -> Intent {
        let target = snapshot(&self.state).starts.and_then(|v| v.panes.get(&pane)?.actions.restart.clone()).unwrap_or_else(stale_restart);
        Intent::Restart { project: test_project_id(), pane, mode, target }
    }

    /// Numbers for new panes, as the host hands them over — here the next
    /// ones up, so that a scenario can name the pane it gets.
    fn numbers(&self) -> Vec<u64> {
        let next = self.state.named.last().map_or(1, |top| top.0 + 1);
        (next..next + 20).collect()
    }

    fn inspect(&mut self, change: impl FnOnce(&mut crate::domain::doors::Inspection)) {
        use crate::domain::doors::{Selected, Observations};
        let (op, check) = self.owed().into_iter().find_map(|effect| match effect {
            Effect::InspectProject { op, check } => Some((op, check)),
            _ => None,
        }).expect("one folder check");
        let selected = check.paths.into_iter().enumerate().map(|(i, path)| Selected {
            resolved: path.clone(), path, key: (1, i as u64), id: format!("folder-{i}"),
            identity: None, git: None, linked: false,
        }).collect();
        let mut result = Ok(Observations { selected, bases: check.bases, ..Default::default() });
        change(&mut result);
        self.send(Event::ProjectInspected { op, result });
    }

    fn team_facts(&self, project: &ProjectId, folder_id: &str, target: &queries::ExistingTeamTarget)
        -> (queries::FolderUsageRead, queries::FolderUsageDisk)
    {
        use crate::domain::doors::{Selected, Observations};
        let state = &self.state;
        let facts = state.starts.facts.as_ref().unwrap();
        let folder = state.world.projects[project].folder(folder_id).unwrap();
        let read = queries::FolderUsageRead {
            page: state.page, seq: facts.seq, project: project.clone(),
            instance: facts.projects[project].instance.clone(), folder_id: folder.id.clone(),
            history: migration::SessionHistory { records: BTreeMap::new(), garbage: 0, foreign: 0, ambiguous: vec![] },
            journal_lines: Some(0), supports_resume: BTreeMap::new(),
        };
        let paths = match target {
            queries::ExistingTeamTarget::ProjectPath { path } =>
                state.world.projects[project].folders.iter().map(|row| row.path.clone()).chain([path.clone()]).collect(),
            _ => vec![folder.path.clone()],
        };
        let selected = paths.into_iter().enumerate().map(|(i, path)| Selected {
            resolved: path.clone(), path, key: (1, i as u64), id: format!("folder-{i}"),
            identity: folder.identity.clone(), git: None, linked: false,
        }).collect();
        let resolved = state.world.teams.values().filter_map(|row| row.at.folder())
            .chain(state.world.panes.values().filter_map(|row| row.start.as_ref()))
            .map(|path| (path.clone(), path.clone())).collect();
        (read, queries::FolderUsageDisk {
            inspection: Some(Observations { selected, ..Default::default() }), resolved, missing: BTreeMap::new(), journal_confirmed: true,
        })
    }

    fn checked_main(&self, folder: &str, share: bool) -> Site {
        let target = queries::ExistingTeamTarget::Main;
        let (read, disk) = self.team_facts(&test_project_id(), folder, &target);
        let preview = read.target_preview(&self.state, None, target, &disk);
        let queries::TeamTargetPreview::Ready { checked, users, .. } = preview else { panic!("{preview:?}") };
        Site::Checked { checked, users, share }
    }

    fn begin_team(&mut self, id: CommandId) -> AskId {
        let (selection, _) = self.state.ops[&id.op].kind.target_selection().unwrap();
        let request = &selection.request;
        let (read, disk) = self.team_facts(&request.project, &request.folder_id, &request.target);
        let ask = self.next_ask();
        self.send(Event::BeginTeam { ask, id, read: Box::new(read), disk: Box::new(disk) });
        ask
    }

    fn intent(&mut self, intent: Intent) -> AskId {
        let ask = self.next_ask();
        let numbers = self.numbers();
        self.send(Event::Assigning { ask, intent, candidates: Vec::new(), numbers, resolved: None });
        ask
    }

    /// A Close as its dialog confirms it: the agents the preview showed are
    /// the ones the person agreed to end.
    fn close(&mut self, mut intent: Intent) -> AskId {
        let shown = super::queries::preview(&self.state, &intent).stops;
        if let Intent::CloseAgent { consent, .. } | Intent::Disband { consent, .. } | Intent::CloseProject { consent, .. } = &mut intent {
            consent.stops = shown;
        }
        self.intent(intent)
    }

    /// The answer an ask got — and it got exactly one, if any.
    fn answer(&self, ask: AskId) -> Option<Answer> {
        let answers: Vec<&Answer> = self
            .log
            .iter()
            .filter_map(|effect| match effect {
                Effect::Answer { ask: to, answer } if *to == ask => Some(answer),
                _ => None,
            })
            .collect();
        assert!(answers.len() <= 1, "{ask:?} answered {} times: {answers:?}", answers.len());
        answers.first().map(|answer| (*answer).clone())
    }

    fn refusal(&self, ask: AskId) -> Option<Refusal> {
        match self.answer(ask) {
            Some(Answer::Refused { refusal }) => Some(refusal),
            _ => None,
        }
    }

    fn accepted_op(&self, ask: AskId) -> OpId {
        match self.answer(ask) {
            Some(Answer::Accepted { op, .. }) => op,
            other => panic!("{ask:?} not accepted: {other:?}"),
        }
    }

    fn owed(&self) -> Vec<Effect> {
        work(&self.state)
            .into_iter()
            .filter_map(|work| match work {
                Owe::Run(effect) => Some(effect),
                Owe::After(..) => None,
            })
            .collect()
    }

    fn timers(&self) -> Vec<Event> {
        work(&self.state)
            .into_iter()
            .filter_map(|work| match work {
                Owe::After(_, event) => Some(event),
                Owe::Run(_) => None,
            })
            .collect()
    }

    fn pending(&self) -> Vec<Due> {
        snapshot(&self.state).commands
    }

    fn pending_matching(&self, pred: impl Fn(&Cmd) -> bool) -> Vec<Due> {
        self.pending().into_iter().filter(|command| pred(&command.cmd)).collect()
    }

    /// Every journal write and removal owed lands.
    fn write_journals(&mut self) {
        for effect in self.owed() {
            match effect {
                Effect::WriteJournal { op, attempt, entry } => {
                    self.disk.insert(op, *entry);
                    self.send(Event::JournalWritten { op, attempt, result: Ok(()) });
                }
                Effect::RemoveJournal { .. } if self.keep_entries => {}
                Effect::RemoveJournal { op, attempt, .. } => {
                    self.disk.remove(&op);
                    self.send(Event::JournalRemoved { op, attempt, result: Ok(()) });
                }
                _ => {}
            }
        }
    }

    /// Journal writes land until none is owed: one at a time, as on disk.
    fn flush_journals(&mut self) {
        for _ in 0..10 {
            if !self.owed().iter().any(|effect| matches!(effect, Effect::WriteJournal { .. } | Effect::RemoveJournal { .. })) {
                return;
            }
            self.write_journals();
        }
    }

    fn outcome_for(&mut self, id: crate::domain::ids::CommandId, cmd: &Cmd) -> Outcome {
        use crate::domain::command::{PlanResult, ProbeResult, StartResult};
        match cmd {
            // A start's look finds the folder; its plan is kept under the
            // asking command's id.
            Cmd::ProbeDir { .. } => Outcome::Start { result: StartResult::Probed { result: ProbeResult::Present } },
            Cmd::PreparePlan { .. } => Outcome::Start { result: StartResult::Prepared { result: PlanResult::Ready { plan: id } } },
            // A size is known for the inputs it was asked at; a launch is
            // handed to the terminal under its own command's id.
            Cmd::Measure { epoch, .. } => {
                Outcome::Start { result: StartResult::Measured { result: crate::domain::command::MeasureResult::Grid { cols: 120, rows: 40, epoch: *epoch } } }
            }
            Cmd::OpenPane { .. } => Outcome::Start { result: StartResult::HandedOff { open: id } },
            Cmd::Fork { .. } => Outcome::Forked { discard: Discard { plugin: "claude".into(), once_started: vec!["/c/scratch".into()], if_never_started: vec!["/c/copy".into()] } },
            // A seat names the members it wrote, as the deck's owner answers one.
            Cmd::AddPane { pane, .. } => {
                self.revision += 1;
                Outcome::Seated { revision: Some(Revision(self.revision)), panes: vec![*pane], remote: vec![] }
            }
            Cmd::AddTeam { members, .. } => {
                self.revision += 1;
                Outcome::Seated { revision: Some(Revision(self.revision)), panes: members.iter().map(|member| member.pane).collect(), remote: vec![] }
            }
            cmd if cmd.owner() == crate::domain::command::Owner::Deck => {
                self.revision += 1;
                Outcome::Applied { revision: Some(Revision(self.revision)) }
            }
            _ => Outcome::Applied { revision: None },
        }
    }

    /// Owners answer every pending command matching `pred`, «applied».
    fn apply(&mut self, pred: impl Fn(&Cmd) -> bool) {
        for command in self.pending_matching(pred) {
            let answered = self.state.ops.get(&command.id.op).and_then(|op| op.sent.get(command.id.index as usize)).is_some_and(|sent| sent.outcome.is_some());
            if answered {
                continue;
            }
            if matches!(command.cmd, Cmd::AddTeam { place: crate::domain::command::TeamPlace::Checking { .. }, .. }
                | Cmd::ChangeTeamTarget { .. }) {
                let ask = self.begin_team(command.id);
                if !matches!(self.answer(ask), Some(Answer::TeamTarget { .. })) { continue; }
            }
            self.carried.push(command.cmd.clone());
            let outcome = self.outcome_for(command.id, &command.cmd);
            self.send(Event::Answered { id: command.id, outcome });
        }
    }

    fn reply(&mut self, pred: impl Fn(&Cmd) -> bool, outcome: Outcome) {
        for command in self.pending_matching(pred) {
            self.send(Event::Answered { id: command.id, outcome: outcome.clone() });
        }
    }

    fn save(&mut self) {
        let revision = Revision(self.revision);
        self.send(Event::DeckSaved { revision });
    }

    fn appear(&mut self, owner: LaunchOwner, attempt: Option<AttemptId>, dir: Option<&str>) -> SessionId {
        self.sessions += 1;
        let session = SessionId(self.sessions);
        self.send(Event::SessionAppeared { session, attempt, owner, dir: dir.map(Dir::new) });
        session
    }

    /// One round of a world that does what it is asked.
    fn round(&mut self) -> bool {
        self.round_with(&|_| Ok(()))
    }

    /// One round of a world that does what it is asked, each cleanup step
    /// with the result `step` gives it.
    fn round_with(&mut self, step: &dyn Fn(&Clean) -> Result<(), CleanError>) -> bool {
        self.round_answering(step, &|_| true)
    }

    /// Drive a world that never answers the commands `unanswered` picks —
    /// a binding report for a launch that never came, say.
    fn drive_leaving(&mut self, unanswered: &dyn Fn(&Cmd) -> bool) {
        for _ in 0..100 {
            if !self.round_answering(&|_| Ok(()), &|cmd| !unanswered(cmd)) {
                return;
            }
        }
        panic!("the machine did not settle: {:#?}", self.state.ops);
    }

    fn observed_branches(&self, op: OpId, path: Dir) -> Event {
        let names = self.state.ops[&op].teardown().unwrap().consent.folders.iter()
            .filter(|f| f.path == path)
            .filter_map(|f| f.branch.clone().map(|name| (name, BRANCH_OBSERVATION.into())))
            .collect();
        Event::BranchesRead { op, path, result: Ok(names) }
    }

    fn round_answering(&mut self, step: &dyn Fn(&Clean) -> Result<(), CleanError>, answered: &dyn Fn(&Cmd) -> bool) -> bool {
        let before = self.state.clone();
        self.write_journals();
        for effect in self.owed() {
            let event = match effect {
                Effect::Probe { op, path, .. } => planned(op, path, false),
                Effect::CreateWorktree { op, .. } => Event::Created { op, result: Ok(birth()) },
                Effect::ReadBranches { op, path, .. } => self.observed_branches(op, path),
                Effect::Clean { op, attempt, slot, step: done, how } => {
                    let result = step(&how);
                    if result.is_ok() && !self.cleaned.contains(&how) {
                        self.cleaned.push(how);
                    }
                    Event::StepDone { slot, attempt, op, step: done, result }
                }
                Effect::Stop { session, .. } => Event::SessionEnded { session },
                Effect::Cancel { op, .. } => Event::Cancelled { op, started: Vec::new() },
                _ => continue,
            };
            self.send(event);
        }
        self.apply(answered);
        self.save();
        // The fork step's hook has ended once its result is in.
        let forks: Vec<OpId> = self.state.ops.iter().filter(|(_, op)| matches!(&op.kind, Kind::Fork(fork) if fork.hook_sent && !fork.hook_ended)).map(|(&id, _)| id).collect();
        for op in forks {
            self.send(Event::HookEnded { op });
        }
        self.state != before
    }

    fn drive(&mut self) {
        self.drive_with(&|_| Ok(()));
    }

    /// Drive a world whose cleanup steps answer as `step` says.
    fn drive_with(&mut self, step: &dyn Fn(&Clean) -> Result<(), CleanError>) {
        for _ in 0..100 {
            if !self.round_with(step) {
                return;
            }
        }
        panic!("the machine did not settle: {:#?}", self.state.ops);
    }
}

fn close_agent(pane: u64) -> Intent {
    Intent::CloseAgent { project: test_project_id(), pane: PaneId(pane), consent: Consent::default() }
}

fn disband(name: &str, consent: Consent) -> Intent {
    Intent::Disband { project: test_project_id(), team: team(name), consent }
}

fn seat(name: &str) -> Intent {
    Intent::Seat { project: test_project_id(), team: team(name), member: draft() }
}

// ---------------------------------------------------------------- the barrier

#[test]
fn nothing_goes_before_the_handshake() {
    let mut sim = Sim::new(Vec::new());
    let ask = sim.intent(close_agent(1));
    assert_eq!(sim.refusal(ask), Some(Refusal::BarrierUp));
    let lease = sim.next_ask();
    sim.send(Event::Lease { ask: lease, lease: LeaseAsk::Launch { project: test_project_id(), owner: LaunchOwner::Pane { pane: PaneId(1) }, dir: None } });
    assert_eq!(sim.refusal(lease), Some(Refusal::BarrierUp));
}

#[test]
fn a_deck_that_did_not_load_keeps_the_barrier_up_and_a_quarantined_one_removes_nothing() {
    for load in [Load::Newer, Load::ReadFailed, Load::QuarantineFailed] {
        let mut sim = Sim::new(Vec::new());
        let ask = sim.next_ask();
        sim.send(Event::Handshake { ask, deck: deck(), load , starts: None });
        assert!(!sim.state.open(), "{load:?}");
        assert!(!snapshot(&sim.state).open, "{load:?}");
    }
    let mut sim = Sim::new(Vec::new());
    let ask = sim.next_ask();
    sim.send(Event::Handshake { ask, deck: deck(), load: Load::Quarantined , starts: None });
    assert!(sim.state.open(), "work goes on");
    assert!(!sim.state.boot.cleans(), "but nothing is removed");
    assert!(sim.pending_matching(|cmd| matches!(cmd, Cmd::RetainTeams { .. })).is_empty(), "no reconciliation by absence");
}

#[test]
fn a_board_is_told_its_project_s_teams_only_once_the_deck_loaded_whole_and_whether_it_is_forgotten() {
    use super::queries::{board_facts, BoardFacts};
    let unknown = BoardFacts { leaving: vec![], teams: None, forgotten: false };
    assert_eq!(board_facts(&Sim::new(Vec::new()).state, &test_project_id()), unknown, "before the handshake");
    let mut quarantined = Sim::new(Vec::new());
    let ask = quarantined.next_ask();
    quarantined.send(Event::Handshake { ask, deck: deck(), load: Load::Quarantined , starts: None });
    assert_eq!(board_facts(&quarantined.state, &test_project_id()), unknown, "a deck that did not load whole");
    let sim = Sim::booted();
    assert_eq!(board_facts(&sim.state, &test_project_id()), BoardFacts { leaving: vec![], teams: Some(vec![team("1"), team("r")]), forgotten: false });
    assert_eq!(board_facts(&sim.state, &ProjectId("ws-x".into())), unknown, "a project the world does not hold");
    let mut forgetting = sim.state.clone();
    forgetting.forgotten.projects.insert(test_project_id());
    assert!(board_facts(&forgetting, &test_project_id()).forgotten);
    let mut a_team_forgotten = sim.state.clone();
    a_team_forgotten.forgotten.teams.insert(team("1"));
    assert_eq!(board_facts(&a_team_forgotten, &test_project_id()).leaving, vec![team("1")]);
    assert!(!board_facts(&a_team_forgotten, &test_project_id()).forgotten, "a team forgotten is not its project");
}

// ---------------------------------------------------------------- a close, end to end

#[test]
fn a_close_answers_only_once_its_entry_is_on_disk_then_forgets_and_retires_before_it_stops() {
    let mut sim = Sim::booted();
    let session = sim.appear(LaunchOwner::Pane { pane: PaneId(2) }, None, Some("/wt/kd-app-1"));
    let ask = sim.intent(close_agent(2));
    assert_eq!(sim.answer(ask), None, "not before the entry is on disk");
    assert!(!sim.state.forgotten.panes.contains(&PaneId(2)));
    sim.write_journals();
    let op = sim.accepted_op(ask);
    assert!(sim.disk.contains_key(&op));
    assert!(sim.state.forgotten.panes.contains(&PaneId(2)), "forgotten once accepted");
    // «Retire» goes first; no stop and no deck command until it is answered.
    assert_eq!(sim.pending_matching(|cmd| matches!(cmd, Cmd::Retire { .. })).len(), 1);
    assert!(sim.pending_matching(|cmd| matches!(cmd, Cmd::RemovePane { .. })).is_empty());
    assert!(!sim.owed().iter().any(|effect| matches!(effect, Effect::Stop { .. })));
    sim.apply(|cmd| matches!(cmd, Cmd::Retire { .. }));
    assert!(sim.owed().contains(&Effect::Stop { session }));
    assert_eq!(sim.pending_matching(|cmd| matches!(cmd, Cmd::RemovePane { .. })).len(), 1);
    sim.drive();
    assert!(sim.state.ops.is_empty(), "done: {:?}", sim.state.ops);
    assert!(sim.disk.is_empty(), "the entry is removed at the end");
    assert!(!sim.state.world.panes.contains_key(&PaneId(2)));
    assert!(sim.log.iter().any(|effect| matches!(effect, Effect::Answer { .. })));
}

fn changes_rows(cmd: &Cmd) -> bool {
    matches!(cmd, Cmd::RemovePane { .. } | Cmd::RemoveTeam { .. } | Cmd::RemoveProject { .. } | Cmd::MarkArchived { .. } | Cmd::MarkStopped { .. } | Cmd::MarkSuspended { .. })
}

#[test]
fn a_refused_deck_change_never_commits_the_world_or_runs_cleanup() {
    for intent in [
        close_agent(2),
        disband("1", consent_for_team_1()),
        close_project(),
        Intent::Archive { project: test_project_id() },
        Intent::Suspend { project: test_project_id(), pane: PaneId(1) },
    ] {
        let mut sim = Sim::booted();
        let before = sim.state.world.clone();
        sim.cleaned.clear();
        sim.carried.clear();
        let ask = sim.close(intent.clone());
        sim.drive_leaving(&changes_rows);
        let op = sim.accepted_op(ask);
        sim.reply(changes_rows, Outcome::Rejected { why: why("failed") });
        sim.drive();
        assert_eq!(sim.state.world, before, "{intent:?}");
        assert!(sim.state.ops.contains_key(&op), "{intent:?}");
        assert_eq!(sim.disk.contains_key(&op), intent.journaled());
        assert!(sim.cleaned.is_empty() && released(&sim).is_empty(), "{intent:?}");
        assert!(!sim.carried.iter().any(Cmd::forgets));

        let retry = sim.timers().into_iter().find(|timer| matches!(timer, Event::Timer(Timer::RetryDeck { .. }))).unwrap();
        let Event::Timer(Timer::RetryDeck { command }) = retry else { unreachable!() };
        sim.send(retry.clone());
        sim.send(retry);
        let due = sim.pending_matching(changes_rows);
        assert_eq!(due.len(), 1);
        assert_ne!(due[0].id, command);
        sim.send(Event::Answered { id: command, outcome: Outcome::Applied { revision: Some(Revision(0)) } });
        assert_eq!(sim.pending_matching(changes_rows).len(), 1);
        sim.apply(changes_rows);
        sim.flush_journals();
        assert_eq!(sim.state.world, before, "the newer revision is not saved yet");
        assert!(sim.cleaned.is_empty() && released(&sim).is_empty());
        sim.drive();
        assert!(sim.state.ops.is_empty() && sim.disk.is_empty());
        assert_ne!(sim.state.world, before);
    }
}

#[test]
fn a_previous_deck_receipt_cannot_override_a_pane_still_on_disk() {
    let mut sim = Sim::booted();
    sim.close(close_agent(2));
    sim.drive_leaving(&changes_rows);
    let mut entry = sim.disk.into_values().next().unwrap();
    entry.commands.iter_mut().find(|sent| changes_rows(&sent.command.cmd)).unwrap().settled = true;
    let mut sim = Sim::booted_with(deck(), vec![entry]);
    sim.drive_leaving(&changes_rows);
    assert_eq!(sim.pending_matching(changes_rows).len(), 1);
    assert!(released(&sim).is_empty() && sim.state.world.panes.contains_key(&PaneId(2)));
    sim.drive();
    assert!(sim.disk.is_empty() && !sim.state.world.panes.contains_key(&PaneId(2)));
}

#[test]
fn invalid_receipts_cannot_spin_or_authorize_cleanup() {
    let mut sim = Sim::booted();
    sim.close(close_project());
    for retry in 0..=3 {
        sim.drive_leaving(&changes_rows);
        sim.reply(changes_rows, Outcome::Unchanged { revision: None });
        sim.drive();
        let timer = sim.timers().into_iter().find(|timer| matches!(timer, Event::Timer(Timer::RetryDeck { .. })));
        assert!(released(&sim).is_empty() && !sim.disk.is_empty());
        assert_eq!(timer.is_some(), retry < 3);
        if let Some(timer) = timer { sim.send(timer); }
    }
}

#[test]
fn refused_removal_blocks_replayed_forgetting_until_the_deck_is_saved() {
    let mut sim = Sim::booted();
    sim.close(disband("1", Consent::default()));
    sim.drive_leaving(&changes_rows);
    sim.reply(changes_rows, Outcome::Rejected { why: why("failed") });
    sim.flush_journals();
    let mut entry = sim.disk.into_values().next().unwrap();
    // A previous launch may already have sent the forgetting before the refusal.
    let id = CommandId { op: entry.op, index: entry.commands.len() as u32 };
    entry.commands.push(crate::domain::journal::Sent {
        command: Command { id, cmd: Cmd::ForgetPaneMail { project: test_project_id(), pane: PaneId(1) } },
        settled: false,
        rejected: None,
    });
    let mut sim = Sim::booted_with(deck(), vec![entry]);
    assert!(sim.pending_matching(|cmd| matches!(cmd, Cmd::ForgetPaneMail { .. })).is_empty());
    let retry = sim.timers().into_iter().find(|timer| matches!(timer, Event::Timer(Timer::RetryDeck { .. }))).unwrap();
    sim.send(retry);
    sim.drive();
    assert!(sim.disk.is_empty() && !sim.state.world.teams.contains_key(&team("1")));
    assert_eq!(sim.carried.iter().filter(|cmd| matches!(cmd, Cmd::ForgetPaneMail { pane: PaneId(1), .. })).count(), 1);
}

#[test]
fn a_refused_archive_settlement_retries_without_repeating_the_cleanup() {
    let mut sim = Sim::booted();
    sim.intent(Intent::Archive { project: test_project_id() });
    sim.drive_leaving(&changes_rows);
    // Exhaust the first write's retries. Settlement has its own budget.
    for _ in 0..3 {
        sim.reply(changes_rows, Outcome::Rejected { why: why("failed") });
        let retry = sim.timers().into_iter().find(|timer| matches!(timer, Event::Timer(Timer::RetryDeck { .. }))).unwrap();
        sim.send(retry);
    }
    sim.drive_leaving(&|cmd| matches!(cmd, Cmd::SettleArchive { .. }));
    let before = sim.cleaned.clone();
    sim.reply(|cmd| matches!(cmd, Cmd::SettleArchive { .. }), Outcome::Rejected { why: why("failed") });
    sim.drive();
    assert_eq!(snapshot(&sim.state).projects[&test_project_id()], ProjectPhase::Archiving);
    assert!(!sim.disk.is_empty());
    let retry = sim.timers().into_iter().find(|timer| matches!(timer, Event::Timer(Timer::RetryDeck { .. }))).unwrap();
    sim.send(retry);
    sim.drive();
    assert!(sim.disk.is_empty());
    assert_eq!(sim.cleaned, before);
    assert_eq!(snapshot(&sim.state).projects[&test_project_id()], ProjectPhase::Archived);
}

// ---------------------------------------------------------------- letting go of a stopped pane

/// What the owners were asked to let go of, in order: each pane, and whether
/// its process is replaced in place.
fn released(sim: &Sim) -> Vec<(PaneId, bool)> {
    sim.carried
        .iter()
        .filter_map(|cmd| match cmd {
            Cmd::Release { pane, in_place, .. } => Some((*pane, *in_place)),
            _ => None,
        })
        .collect()
}

/// The launch lets go of a stopped pane once its session is over — never
/// while the process still runs in the slot it would empty — and once.
#[test]
fn a_stop_releases_its_pane_once_its_session_is_over_and_never_before() {
    let mut sim = Sim::booted();
    let session = sim.appear(LaunchOwner::Pane { pane: PaneId(1) }, None, Some("/wt/kd-app-1"));
    sim.intent(Intent::Suspend { project: test_project_id(), pane: PaneId(1) });
    sim.write_journals();
    sim.apply(|cmd| matches!(cmd, Cmd::Retire { .. }));
    assert!(sim.owed().contains(&Effect::Stop { session }), "stopping");
    assert_eq!(sim.pending_matching(|cmd| matches!(cmd, Cmd::MarkSuspended { .. })).len(), 1, "the row is marked first");
    assert!(sim.pending_matching(|cmd| matches!(cmd, Cmd::Release { .. })).is_empty(), "not while its session lives");
    sim.send(Event::SessionEnded { session });
    assert!(sim.pending_matching(|cmd| matches!(cmd, Cmd::Release { .. })).is_empty());
    sim.apply(changes_rows);
    sim.save();
    let due: Vec<Cmd> = sim.pending_matching(|cmd| matches!(cmd, Cmd::Release { .. })).into_iter().map(|due| due.cmd).collect();
    assert_eq!(due, vec![Cmd::Release { project: test_project_id(), pane: PaneId(1), in_place: false, expected_open: None }]);
    sim.drive();
    assert_eq!(released(&sim), vec![(PaneId(1), false)], "once");
}

/// A pane with no session in this launch is let go of all the same: its slot
/// may hold a launch the start boundary cancelled, or an exit card.
#[test]
fn a_stop_releases_a_pane_that_has_no_session() {
    let mut sim = Sim::booted();
    sim.intent(Intent::Suspend { project: test_project_id(), pane: PaneId(1) });
    sim.drive();
    assert_eq!(released(&sim), vec![(PaneId(1), false)]);
}

/// Only a restart keeps its pane and replaces the process in it.
#[test]
fn only_a_restart_releases_its_pane_in_place() {
    for (intent, in_place) in [
        (Intent::Restart { project: test_project_id(), target: stale_restart(), pane: PaneId(1), mode: RestartMode::Resume }, true),
        (Intent::Suspend { project: test_project_id(), pane: PaneId(1) }, false),
        (close_agent(1), false),
    ] {
        let (mut sim, _, _) = fresh_and_running();
        let intent = if in_place { sim.restart_request(PaneId(1), RestartMode::Fresh) } else { intent };
        sim.close(intent.clone());
        sim.drive();
        assert_eq!(released(&sim), vec![(PaneId(1), in_place)], "{intent:?}");
    }
}

/// A teardown of many lets go of each of its panes, and of no other.
#[test]
fn a_teardown_of_many_releases_each_of_its_panes() {
    let mut sim = Sim::booted();
    sim.close(disband("1", consent_for_team_1()));
    sim.drive();
    assert_eq!(released(&sim), vec![(PaneId(1), false), (PaneId(2), false)], "the team's members");

    let mut sim = Sim::booted();
    sim.intent(Intent::Archive { project: test_project_id() });
    sim.drive();
    assert_eq!(released(&sim), vec![(PaneId(1), false), (PaneId(2), false), (PaneId(3), false)], "the project's panes");
}

/// The page's answer is part of the operation: a stop is not over until its
/// panes are let go of.
#[test]
fn a_stop_is_not_over_until_its_pane_is_released() {
    let mut sim = Sim::booted();
    let session = sim.appear(LaunchOwner::Pane { pane: PaneId(1) }, None, Some("/wt/kd-app-1"));
    sim.intent(Intent::Suspend { project: test_project_id(), pane: PaneId(1) });
    sim.send(Event::SessionEnded { session });
    for _ in 0..5 {
        sim.write_journals();
        sim.apply(|cmd| !matches!(cmd, Cmd::Release { .. }));
        sim.save();
    }
    assert!(!sim.state.ops.is_empty(), "it waits for the release");
    sim.drive();
    assert!(sim.state.ops.is_empty(), "and ends once answered: {:?}", sim.state.ops);
}

/// A teardown restored from its entry has nothing of this launch to let go
/// of: no slot here ever held its panes' processes.
#[test]
fn a_teardown_restored_at_boot_releases_nothing() {
    let close = Entry {
        op: OpId(7),
        project: test_project_id(),
        work: Work::Close {
            progress: Default::default(),
            target: Target::Agent { pane: PaneId(1) },
            teams: vec![],
            panes: vec![PaneId(1)],
            consent: Consent::default(),
            removals: vec![],
            space: None,
        },
        joined: vec![],
        commands: vec![],
        done: vec![],
    };
    let mut sim = Sim::booted_with(deck(), vec![close]);
    sim.drive();
    assert!(sim.state.ops.is_empty(), "the close ran to its end: {:?}", sim.state.ops);
    assert_eq!(released(&sim), vec![]);
}

/// What the plugins' owner was asked to let go of: each project whose
/// plugins' terminals go, in order.
fn plugins_released(sim: &Sim) -> Vec<ProjectId> {
    sim.carried
        .iter()
        .filter_map(|cmd| match cmd {
            Cmd::ReleasePlugins { project } => Some(project.clone()),
            _ => None,
        })
        .collect()
}

fn close_project() -> Intent {
    Intent::CloseProject { project: test_project_id(), consent: Consent::default() }
}

/// A project's close lets go of the terminals its plugins kept once their
/// sessions are over — never while one still runs.
#[test]
fn a_project_s_close_releases_its_plugins_once_their_sessions_are_over() {
    let mut sim = Sim::booted();
    let session = sim.appear(LaunchOwner::Plugin { plugin: "run".into(), project: test_project_id() }, None, None);
    sim.close(close_project());
    sim.write_journals();
    sim.apply(|cmd| matches!(cmd, Cmd::Retire { .. }));
    assert!(sim.owed().contains(&Effect::Stop { session }), "stopping");
    assert!(sim.pending_matching(|cmd| matches!(cmd, Cmd::ReleasePlugins { .. })).is_empty(), "not while its session lives");
    sim.send(Event::SessionEnded { session });
    assert!(sim.pending_matching(|cmd| matches!(cmd, Cmd::ReleasePlugins { .. })).is_empty());
    sim.apply(changes_rows);
    sim.save();
    let due: Vec<Cmd> = sim.pending_matching(|cmd| matches!(cmd, Cmd::ReleasePlugins { .. })).into_iter().map(|due| due.cmd).collect();
    assert_eq!(due, vec![Cmd::ReleasePlugins { project: test_project_id() }]);
}

/// Only a close that forgets the project lets go of its plugins' terminals,
/// and once: an archive keeps the project to come back to, and a team's or
/// an agent's teardown leaves the project's plugins alone.
#[test]
fn only_a_project_s_close_releases_its_plugins() {
    for (intent, released) in [
        (close_project(), vec![test_project_id()]),
        (Intent::Archive { project: test_project_id() }, vec![]),
        (disband("1", consent_for_team_1()), vec![]),
        (close_agent(1), vec![]),
        (Intent::Suspend { project: test_project_id(), pane: PaneId(1) }, vec![]),
        (Intent::Restart { project: test_project_id(), target: stale_restart(), pane: PaneId(1), mode: RestartMode::Resume }, vec![]),
    ] {
        let mut sim = Sim::booted();
        sim.close(intent.clone());
        sim.drive();
        assert_eq!(plugins_released(&sim), released, "{intent:?}");
    }
}

/// The plugins' owner's answer is part of the close: it is not over until
/// their terminals are let go of.
#[test]
fn a_project_s_close_is_not_over_until_its_plugins_are_released() {
    let mut sim = Sim::booted();
    sim.close(close_project());
    sim.drive_leaving(&|cmd| matches!(cmd, Cmd::ReleasePlugins { .. }));
    assert!(!sim.state.ops.is_empty(), "it waits for the plugins' release");
    assert_eq!(sim.pending_matching(|cmd| matches!(cmd, Cmd::ReleasePlugins { .. })).len(), 1);
    sim.drive();
    assert!(sim.state.ops.is_empty(), "and ends once answered: {:?}", sim.state.ops);
}

/// A project's close restored at boot asks no release of its plugins: no
/// terminal of this launch was ever theirs. One a past launch sent and never
/// heard answered is asked again under its own id.
#[test]
fn a_project_s_close_restored_at_boot_asks_again_only_the_release_it_had_sent() {
    let close = |commands| Entry {
        op: OpId(7),
        project: test_project_id(),
        work: Work::Close {
            progress: Default::default(),
            target: Target::Project,
            teams: vec![team("1"), team("r")],
            panes: vec![PaneId(1), PaneId(2), PaneId(3)],
            consent: Consent::default(),
            removals: vec![],
            space: None,
        },
        joined: vec![],
        commands,
        done: vec![],
    };
    let mut sim = Sim::booted_with(deck(), vec![close(vec![])]);
    sim.drive();
    assert!(sim.state.ops.is_empty(), "the close ran to its end: {:?}", sim.state.ops);
    assert_eq!(plugins_released(&sim), vec![]);

    // Sent after a pane's release that was answered: it keeps its place.
    let journaled = |index, cmd, settled| crate::domain::journal::Sent {
        command: crate::domain::command::Command { id: CommandId { op: OpId(7), index }, cmd },
        settled,
        rejected: None,
    };
    let sent = CommandId { op: OpId(7), index: 1 };
    let answered = journaled(0, Cmd::Release { project: test_project_id(), pane: PaneId(1), in_place: false, expected_open: None }, true);
    let unanswered = journaled(1, Cmd::ReleasePlugins { project: test_project_id() }, false);
    let mut sim = Sim::booted_with(deck(), vec![close(vec![answered, unanswered])]);
    assert!(sim.pending_matching(|cmd| matches!(cmd, Cmd::ReleasePlugins { .. })).is_empty());
    sim.apply(changes_rows);
    sim.save();
    let due: Vec<CommandId> = sim.pending_matching(|cmd| matches!(cmd, Cmd::ReleasePlugins { .. })).into_iter().map(|due| due.id).collect();
    assert_eq!(due, vec![sent], "under its own id");
    sim.drive();
    assert!(sim.state.ops.is_empty(), "the close ran to its end: {:?}", sim.state.ops);
    assert_eq!(plugins_released(&sim), vec![test_project_id()], "asked once");
}

#[test]
fn retire_that_is_never_answered_holds_a_close_only_until_its_timer() {
    let mut sim = Sim::booted();
    sim.intent(close_agent(2));
    sim.write_journals();
    let op = *sim.state.ops.keys().next().unwrap();
    assert!(sim.timers().contains(&Event::Timer(Timer::Retire { op })));
    sim.send(Event::Timer(Timer::Retire { op }));
    assert_eq!(sim.pending_matching(|cmd| matches!(cmd, Cmd::RemovePane { .. })).len(), 1, "the close went on");
}

#[test]
fn a_disband_deletes_its_folder_by_consent_and_forgets_its_tasks_and_mail() {
    let mut sim = Sim::booted();
    let ask = sim.close(disband("1", consent_for_team_1()));
    sim.drive();
    assert!(matches!(sim.answer(ask), Some(Answer::Accepted { .. })));
    let (repo, path) = (Dir::new("/repo"), Dir::new("/wt/kd-app-1"));
    assert!(sim.cleaned.contains(&Clean::Disarm { dir: path.clone() }));
    assert!(sim.cleaned.iter().any(|c| matches!(c, Clean::Checkout { ticket, .. } if ticket.path == path && ticket.repo == repo)));
    assert!(sim.cleaned.iter().any(|c| matches!(c, Clean::BranchAt { ticket, .. } if ticket.branch == "kd/app/1" && ticket.repo == repo)));
    assert!(!sim.cleaned.iter().any(|clean| matches!(clean, Clean::Stores { .. })), "a team's close leaves the project's stores alone");
    assert!(!sim.carried.contains(&Cmd::DeleteTeamTasks { project: test_project_id(), team: team("1") }));
    assert!(sim.carried.contains(&Cmd::ForgetPaneMail { project: test_project_id(), pane: PaneId(1) }));
    assert!(sim.carried.contains(&Cmd::ForgetPaneMail { project: test_project_id(), pane: PaneId(2) }));
    assert!(!sim.state.world.teams.contains_key(&team("1")));
    assert!(!sim.state.world.panes.contains_key(&PaneId(1)) && !sim.state.world.panes.contains_key(&PaneId(2)));
    assert!(sim.state.world.panes.contains_key(&PaneId(3)), "the other team stays");
    assert!(sim.state.forgotten.teams.contains(&team("1")));
}

#[test]
fn a_close_plans_each_folder_before_its_first_step_and_removes_the_checkout_before_its_branches() {
    let mut sim = Sim::booted();
    sim.close(disband("1", consent_for_team_1()));
    for _ in 0..4 {
        sim.write_journals();
        sim.apply(|_| true);
        sim.save();
        for effect in sim.owed() {
            if let Effect::Stop { session, .. } = effect {
                sim.send(Event::SessionEnded { session });
            }
        }
    }
    let op = *sim.state.ops.keys().next().unwrap();
    let reads: Vec<Effect> = sim.owed().into_iter().filter(|effect| matches!(effect, Effect::ReadBranches { .. })).collect();
    assert_eq!(reads.len(), 1, "the plan is read first: {:?}", sim.owed());
    sim.send(Event::BranchesRead { op, path: Dir::new("/wt/kd-app-1"), result: Ok(vec![("feature".into(), "b".repeat(40))]) });
    assert!(!sim.owed().iter().any(|effect| matches!(effect, Effect::Clean { how: Clean::Checkout { .. }, .. })), "not before the plan is on disk");
    sim.flush_journals();
    let Some(Entry { work: Work::Close { removals, .. }, .. }) = sim.disk.get(&op) else { panic!("an entry") };
    assert_eq!(removals[0].branches, ["kd/app/1"]);
    assert!(removals[0].observations.is_empty());
    assert!(!removals[0].observations.contains_key("kd/app/1"), "consent alone proves no tip");
    // Plantings first, then the checkout, then its branches.
    let owed = sim.owed();
    assert!(owed.iter().any(|effect| matches!(effect, Effect::Clean { how: Clean::Disarm { .. }, .. })));
    assert!(!owed.iter().any(|effect| matches!(effect, Effect::Clean { how: Clean::Checkout { .. } | Clean::BranchAt { .. }, .. })));
    for effect in owed {
        if let Effect::Clean { op, slot, step, how: Clean::Disarm { .. }, .. } = effect {
            sim.send(Event::StepDone { slot, attempt: 0, op, step, result: Ok(()) });
        }
    }
    let owed = sim.owed();
    assert!(owed.iter().any(|effect| matches!(effect, Effect::Clean { how: Clean::Checkout { .. }, .. })));
    assert!(!owed.iter().any(|effect| matches!(effect, Effect::Clean { how: Clean::BranchAt { .. }, .. })), "branches wait for the checkout");
    sim.drive();
    assert!(!sim.cleaned.iter().any(|step| matches!(step, Clean::BranchAt { .. })));
    assert!(sim.state.ops[&op].owed);
    assert!(sim.warnings().iter().any(|w| matches!(w, Warning::StepFailed { step: Step::Branch { .. }, .. })));
}

#[test]
fn a_close_retries_only_the_unsuccessful_branch_step_from_its_recorded_owner() {
    let mut sim = Sim::booted();
    sim.close(disband("1", consent_for_team_1()));
    sim.drive_with(&failing(|how| matches!(how, Clean::BranchAt { .. })));
    let entry = sim.disk.values().next().unwrap().clone();
    assert!(entry.done.contains(&Step::Checkout { path: Dir::new("/wt/kd-app-1") }));
    assert!(sim.state.ops[&entry.op].owed);
    let mut facts = deck();
    facts.projects[0].teams.remove(0);
    facts.projects[0].panes.retain(|p| p.team != team("1"));
    let mut next = Sim::booted_with(facts.clone(), vec![entry.clone()]);
    next.drive();
    assert!(!next.cleaned.iter().any(|c| matches!(c, Clean::Checkout { .. })));
    assert!(next.cleaned.iter().any(|c| matches!(c, Clean::BranchAt { ticket, .. } if **ticket == owned(1).ticket)));
    assert!(next.disk.is_empty());

    let mut missing = Sim::new(vec![entry.clone()]);
    missing.send(Event::Handshake { ask: AskId(1), deck: facts, load: Load::Loaded, starts: None });
    missing.drive();
    assert_eq!(missing.disk[&entry.op], entry);
    assert!(!missing.cleaned.iter().any(|c| matches!(c, Clean::BranchAt { .. } | Clean::Checkout { .. })));
}

#[test]
fn a_branch_waits_for_its_own_checkout_not_the_first_of_its_repository() {
    let mut facts = deck();
    facts.projects[0].teams.push(TeamFacts { common: None, id: team("2"), at: TeamAtFacts::Attached { cwd: Dir::new("/wt/kd-app-2"), branch: Some("kd/app/2".into()) } });
    let mut sim = Sim::booted_with(facts, Vec::new());
    sim.state.receipts.push(owned(2));
    sim.drive();
    let whole = Intent::CloseProject { project: test_project_id(), consent: Consent::default() };
    let offered = shown(&sim, &whole);
    assert_eq!(offered.folders.len(), 2);
    sim.intent(Intent::CloseProject {
        project: test_project_id(),
        consent: Consent { stops: offered.stops, folders: offered.folders, tickets: offered.creations },
    });
    let second = Step::Branch { repo: Dir::new("/repo"), name: "kd/app/2".into() };
    for _ in 0..20 {
        sim.write_journals();
        for effect in sim.owed() {
            let event = match effect {
                Effect::ReadBranches { op, path, .. } => sim.observed_branches(op, path),
                Effect::Stop { session, .. } => Event::SessionEnded { session },
                // The first checkout of the repository goes; the second stays.
                Effect::Clean { op, slot, step, how: Clean::Checkout { ticket, .. }, .. } if ticket.path == Dir::new("/wt/kd-app-1") => Event::StepDone { slot, attempt: 0, op, step, result: Ok(()) },
                Effect::Clean { op, slot, step, how: Clean::Disarm { .. } | Clean::Stores { .. }, .. } => Event::StepDone { slot, attempt: 0, op, step, result: Ok(()) },
                Effect::Clean { step, .. } if step == second => panic!("the second branch went before its checkout"),
                _ => continue,
            };
            sim.send(event);
        }
        sim.apply(|_| true);
        sim.save();
    }
    let checkout = Step::Checkout { path: owned(2).ticket.path };
    let branch = Step::Branch { repo: Dir::new("/repo"), name: "kd/app/1".into() };
    let owed = sim.owed();
    let checkout_slot = owed.iter().find_map(|e| match e {
        Effect::Clean { step, slot, .. } if *step == checkout => *slot,
        _ => None,
    }).unwrap();
    let worker = owed.iter().find(|e| matches!(e, Effect::Clean { step, .. } if *step == branch)).unwrap();
    let Effect::Clean { op, attempt, slot, .. } = *worker else { unreachable!() };
    for wrong in [slot, None, Some(usize::MAX)] {
        sim.send(Event::StepDone { op, attempt, slot: wrong, step: checkout.clone(), result: Ok(()) });
        assert_eq!(sim.owed(), owed);
    }
    sim.send(Event::StepDone { op, attempt, slot: Some(checkout_slot), step: checkout, result: Err("busy".into()) });
    assert!(sim.owed().contains(worker), "journaling a sibling must not restart branch deletion");

    // Retry both failures, then only the branch that failed again.
    sim.drive_with(&failing(|how| matches!(how, Clean::BranchAt { .. })));
    let first = snapshot(&sim.state).close_failures.unwrap().remove(0);
    assert!(first.can_resolve);
    assert_eq!(first.failures.len(), 2);
    let failed_branch = CloseGitFailure::Branch { repo: Dir::new("/repo"), name: "kd/app/1".into(), reason: CloseGitReason::Unknown };
    assert!(first.failures.contains(&failed_branch));
    let retry = sim.intent(resolve_close(&first, CloseAction::Retry));
    assert!(sim.answer(retry).is_none());
    assert!(!sim.owed().iter().any(|effect| matches!(effect, Effect::Clean { .. })));
    sim.write_journals();
    assert_eq!(sim.accepted_op(retry), op);
    sim.send(Event::StepDone { op, attempt: first.attempt, slot, step: branch.clone(), result: Ok(()) });
    sim.drive_with(&|how| match how {
        Clean::BranchAt { ticket, .. } if ticket.branch == "kd/app/1" => Err("still in use".into()),
        Clean::Checkout { ticket, .. } if ticket.path == owned(2).ticket.path => Ok(()),
        Clean::BranchAt { ticket, .. } if ticket.branch == "kd/app/2" => Ok(()),
        _ => panic!("repeated completed work: {how:?}"),
    });
    let again = snapshot(&sim.state).close_failures.unwrap().remove(0);
    assert!(again.can_resolve && again.attempt != first.attempt);
    assert_eq!(again.failures.len(), 1);
    assert_eq!(again.failures[0], failed_branch);
    let stale = sim.intent(resolve_close(&first, CloseAction::Keep));
    assert_eq!(sim.refusal(stale), Some(Refusal::Changed));
    let retry = sim.intent(resolve_close(&again, CloseAction::Retry));
    sim.drive_with(&|how| {
        assert!(matches!(how, Clean::BranchAt { ticket, .. } if **ticket == owned(1).ticket));
        Ok(())
    });
    assert_eq!(sim.accepted_op(retry), op);
    assert!(sim.disk.is_empty());
}

fn resolve_close(failure: &snapshot::CloseFailure, action: CloseAction) -> Intent {
    Intent::ResolveClose { project: failure.project.clone(), op: failure.op, attempt: failure.attempt, action }
}

#[test]
fn project_close_keeps_the_checkout_across_a_crash_only_after_the_choice_is_durable() {
    let mut sim = Sim::booted();
    let ask = sim.close(Intent::CloseProject { project: test_project_id(), consent: consent_for_team_1() });
    let reason = CloseGitReason::Refused { code: keepdeck_lifecycle_api::worktree::Failure::ExternalFilter };
    sim.drive_with(&|how| match how {
        Clean::Checkout { .. } => Err(CleanError { reason, detail: "diagnostic".into() }),
        _ => Ok(()),
    });
    let op = sim.accepted_op(ask);
    let failure = snapshot(&sim.state).close_failures.unwrap().remove(0);
    assert_eq!(failure.failures, [CloseGitFailure::Checkout { path: owned(1).ticket.path, reason }]);
    assert_eq!(failure.name.as_deref(), Some("app"));
    assert!(failure.can_resolve && sim.state.world.projects.is_empty());
    let boot = |entry: &Entry| {
        let saved = serde_json::from_slice(&serde_json::to_vec(entry).unwrap()).unwrap();
        let mut next = Sim::booted_with(DeckFacts { projects: Vec::new() }, vec![saved]);
        next.drive_with(&|how| {
            assert!(matches!(how, Clean::Retain { .. }), "already settled or waiting for the person: {how:?}");
            Ok(())
        });
        next
    };
    let mut next = boot(&sim.disk[&op]);
    assert_eq!(snapshot(&next.state).close_failures, Some(vec![failure.clone()]));
    let keep = || resolve_close(&failure, CloseAction::Keep);
    let ask = next.intent(keep());
    let pending = snapshot::CloseFailure { can_resolve: false, ..failure.clone() };
    assert_eq!(snapshot(&next.state).close_failures, Some(vec![pending]));
    let duplicate = next.intent(resolve_close(&failure, CloseAction::Retry));
    assert_eq!(next.refusal(duplicate), Some(Refusal::Changed));
    let [Effect::WriteJournal { attempt, .. }] = next.owed()[..] else { panic!("only the decision is due") };
    next.send(Event::JournalWritten { op, attempt, result: Err("read only".into()) });
    assert_eq!(next.refusal(ask), Some(Refusal::JournalUnavailable));
    assert_eq!(snapshot(&next.state).close_failures, Some(vec![failure.clone()]));
    let ask = next.intent(keep());
    assert!(next.answer(ask).is_none());
    next.write_journals();
    assert_eq!(next.accepted_op(ask), op);
    assert!(matches!(next.owed()[..], [Effect::RemoveJournal { .. }]));
    assert_eq!(next.disk[&op].done, sim.disk[&op].done, "kept does not mean deleted");
    assert!(boot(&next.disk[&op]).disk.is_empty());
}

/// Lost too early, a receipt leaves a close that no launch can finish, or a
/// kept worktree without its proof. Kept too long, it holds its folder.
#[test]
fn a_receipt_goes_only_with_the_checkout_and_branch_its_entry_records_as_removed() {
    // Another creation, at the path of the first.
    let mut twin = owned(1);
    twin.team = team("gone");
    twin.ticket.plan.as_mut().unwrap().attempt = "twin".into();
    let boot = |deck: DeckFacts, journal: Vec<Entry>, receipts: Vec<Receipt>| {
        let mut sim = Sim::new(journal);
        sim.state.receipts = receipts;
        sim.send(Event::Handshake { ask: AskId(1), deck, load: Load::Loaded, starts: None });
        sim
    };
    let spent = |sim: &Sim| sim.owed().into_iter().find_map(|effect| match effect {
        Effect::RemoveJournal { spent, .. } => Some(spent.to_vec()),
        _ => None,
    });
    // A crash on either side of the receipt's removal.
    let crashed = |entry: &Entry, kept: &[Receipt]| {
        for before in [vec![owned(1)], vec![]] {
            let mut next = boot(DeckFacts { projects: Vec::new() }, vec![entry.clone()], [before.as_slice(), kept].concat());
            next.drive();
            assert!(!next.cleaned.iter().any(|how| matches!(how, Clean::Checkout { .. } | Clean::BranchAt { .. })));
            assert!(next.disk.is_empty());
            assert_eq!(next.state.receipts, kept);
        }
    };

    // Kept: one branch of two. Its checkout alone is gone.
    let mut facts = deck();
    facts.projects[0].teams.push(TeamFacts { common: None, id: team("2"), at: TeamAtFacts::Attached { cwd: Dir::new("/wt/kd-app-2"), branch: Some("kd/app/2".into()) } });
    let mut sim = boot(facts, Vec::new(), vec![owned(1), owned(2), twin.clone()]);
    sim.drive();
    let offered = shown(&sim, &Intent::CloseProject { project: test_project_id(), consent: Consent::default() });
    sim.intent(Intent::CloseProject { project: test_project_id(), consent: Consent { stops: offered.stops, folders: offered.folders, tickets: offered.creations } });
    sim.keep_entries = true;
    sim.drive_with(&failing(|how| matches!(how, Clean::BranchAt { ticket, .. } if ticket.branch == "kd/app/2")));
    assert_eq!(sim.state.receipts.len(), 3, "nothing goes while the person decides");
    let failure = snapshot(&sim.state).close_failures.unwrap().remove(0);
    sim.intent(resolve_close(&failure, CloseAction::Keep));
    sim.drive();
    assert_eq!(spent(&sim), Some(vec![owned(1)]));
    crashed(&sim.disk[&failure.op], &[owned(2), twin.clone()]);

    // The last step is on disk before the receipt goes.
    let branch = Step::Branch { repo: Dir::new("/repo"), name: "kd/app/1".into() };
    let disbanding = || {
        let mut sim = boot(deck(), Vec::new(), vec![owned(1), twin.clone()]);
        sim.drive();
        sim.keep_entries = true;
        sim.close(disband("1", consent_for_team_1()));
        for _ in 0..100 {
            sim.round();
            let last = sim.owed().into_iter().find_map(|effect| match effect {
                Effect::WriteJournal { op, attempt, entry } if entry.done.contains(&branch) => Some((op, attempt)),
                _ => None,
            });
            if let Some((op, attempt)) = last {
                assert_eq!(spent(&sim), None);
                return (sim, op, attempt);
            }
        }
        panic!("the branch's removal was never written");
    };
    let (mut sim, op, attempt) = disbanding();
    sim.send(Event::JournalWritten { op, attempt, result: Err("disk full".into()) });
    assert_eq!(spent(&sim), Some(Vec::new()), "over, but with no proof on disk");

    let (mut sim, op, _) = disbanding();
    sim.drive();
    assert_eq!(spent(&sim), Some(vec![owned(1)]));
    crashed(&sim.disk[&op], std::slice::from_ref(&twin));
    let Some(Effect::RemoveJournal { attempt, .. }) = sim.owed().into_iter().find(|effect| matches!(effect, Effect::RemoveJournal { .. })) else { panic!() };
    sim.send(Event::JournalRemoved { op, attempt, result: Err("read only".into()) });
    assert!(sim.state.ops[&op].owed && sim.state.receipts.contains(&owned(1)));
}

#[test]
fn project_close_cannot_waive_other_cleanup_alongside_a_git_refusal() {
    let mut sim = Sim::booted();
    sim.close(Intent::CloseProject { project: test_project_id(), consent: consent_for_team_1() });
    let root = Clean::Disarm { dir: Dir::new("/repo") };
    sim.drive_with(&failing(|how| *how == root || matches!(how, Clean::Stores { .. } | Clean::Checkout { .. })));
    let failure = snapshot(&sim.state).close_failures.unwrap().remove(0);
    assert!(!failure.can_resolve);
    for action in [CloseAction::Retry, CloseAction::Keep] {
        let ask = sim.intent(resolve_close(&failure, action));
        assert_eq!(sim.refusal(ask), Some(Refusal::Changed));
    }
    let mut next = Sim::booted_with(DeckFacts { projects: vec![] }, sim.disk.into_values().collect());
    next.drive();
    assert!(next.cleaned.contains(&Clean::Stores { project: test_project_id() }));
    assert!(next.cleaned.contains(&root));
    assert!(!next.cleaned.iter().any(|how| matches!(how, Clean::Checkout { .. } | Clean::BranchAt { .. })));
    assert!(snapshot(&next.state).close_failures.unwrap()[0].can_resolve);
}

#[test]
fn project_close_replays_only_unpaid_board_and_mail_cleanup_before_allowing_a_git_choice() {
    let mut sim = Sim::booted();
    sim.close(Intent::CloseProject { project: test_project_id(), consent: consent_for_team_1() });
    let board = Cmd::ForgetBoards { project: test_project_id() };
    let mail = Cmd::ForgetPaneMail { project: test_project_id(), pane: PaneId(1) };
    let unpaid = |cmd: &Cmd| *cmd == board || *cmd == mail;
    let refused = Outcome::Rejected { why: why("failed") };
    let fail_git = failing(|how| matches!(how, Clean::Checkout { .. }));
    for _ in 0..100 {
        if !sim.round_answering(&fail_git, &|cmd| !unpaid(cmd)) { break }
    }
    sim.reply(unpaid, refused.clone());
    sim.drive_with(&fail_git);
    let failure = snapshot(&sim.state).close_failures.unwrap().remove(0);
    assert!(!failure.can_resolve);
    let boot = |sim: Sim| {
        let mut next = Sim::booted_with(DeckFacts { projects: vec![] }, sim.disk.into_values().collect());
        next.drive_leaving(&|cmd| matches!(cmd, Cmd::ForgetPaneMail { .. } | Cmd::ForgetBoards { .. }));
        assert!(!next.cleaned.iter().any(|how| matches!(how, Clean::Checkout { .. } | Clean::BranchAt { .. })));
        let ask = next.intent(resolve_close(&failure, CloseAction::Keep));
        assert_eq!(next.refusal(ask), Some(Refusal::Changed));
        next
    };
    let mut next = boot(sim);
    assert_eq!(next.pending_matching(unpaid).len(), 2);
    assert!(!next.pending().iter().any(|due| matches!(due.cmd, Cmd::ForgetPaneMail { .. }) && due.cmd != mail));
    next.reply(|cmd| *cmd == board, refused);
    next.drive();
    assert!(!snapshot(&next.state).close_failures.unwrap()[0].can_resolve);
    let mut last = boot(next);
    assert_eq!(last.pending_matching(unpaid).len(), 1);
    assert!(last.pending().iter().any(|due| due.cmd == board));
    last.drive();
    assert_eq!(snapshot(&last.state).close_failures, Some(vec![snapshot::CloseFailure { can_resolve: true, ..failure }]));
}

#[test]
fn a_failed_cleanup_step_keeps_the_entry_and_the_place_and_says_the_worktree_was_not_deleted() {
    let mut sim = Sim::booted();
    sim.close(disband("1", consent_for_team_1()));
    for _ in 0..30 {
        sim.write_journals();
        sim.apply(|_| true);
        sim.save();
        for effect in sim.owed() {
            let event = match effect {
                Effect::ReadBranches { op, path, .. } => Event::BranchesRead { op, path, result: Ok(Vec::new()) },
                Effect::Clean { op, slot, step, how: Clean::Checkout { .. }, .. } => Event::StepDone { slot, attempt: 0, op, step, result: Err("busy".into()) },
                Effect::Clean { op, slot, step, .. } => Event::StepDone { slot, attempt: 0, op, step, result: Ok(()) },
                Effect::Stop { session, .. } => Event::SessionEnded { session },
                _ => continue,
            };
            sim.send(event);
        }
    }
    let (op, entry) = sim.disk.iter().next().expect("the entry stays");
    assert!(sim.state.ops[op].owed, "a debt for the next launch");
    assert!(!entry.done.iter().any(|step| matches!(step, Step::Checkout { .. })));
    let warnings = sim.warnings();
    assert!(
        warnings.iter().any(|warning| matches!(warning, Warning::StepFailed { op: failed, step: Step::Checkout { .. }, reason } if failed == op && reason == "busy")),
        "the step that failed, with git's reason: {warnings:?}"
    );
    assert!(warnings.contains(&Warning::StepsFailed { op: *op, failed: 1 }), "and that a step is owed: {warnings:?}");
    let notice = sim.state.ops[op].sent.iter().any(|sent| matches!(sent.cmd, Cmd::WorktreeNotDeleted { .. }));
    assert!(notice, "«worktree not deleted», as today");
    // The place stays held: a new team does not get number 1.
    let create = sim.intent(Intent::CreateTeam { project: test_project_id(), team: team("new"), site: Site::New { place: None, base: None, source: from_root() }, draft: draft(), members: vec![] });
    let probe = sim.owed().into_iter().find_map(|effect| match effect {
        Effect::Probe { path, .. } => Some(path),
        _ => None,
    });
    assert_eq!(probe, Some(Dir::new("/wt/kd-app-2")), "{:?}", sim.answer(create));
}

/// Git removes linked worktrees only. A team may stand in a folder that is
/// none, shown as such by the preview: no removal is tried that git would
/// refuse for good, so nothing stays owed and the folder is free again. The
/// close is not told either that it changed since it was shown.
#[test]
fn a_folder_that_is_no_worktree_is_left_and_nothing_stays_owed() {
    let whole = Intent::CloseProject { project: test_project_id(), consent: Consent::default() };
    for close in [disband("1", Consent::default()), whole] {
        let mut sim = Sim::booted();
        let asked = shown(&sim, &close);
        let folders = asked.folders.into_iter().map(|folder| Folder { stays: true, ..folder }).collect();
        let consent = Consent { stops: asked.stops, folders, tickets: asked.creations };
        let ask = sim.close(match close {
            Intent::Disband { project, team, .. } => Intent::Disband { project, team, consent },
            _ => Intent::CloseProject { project: test_project_id(), consent },
        });
        assert_eq!(sim.refusal(ask), None);
        // Git's answer to a removal of what is no worktree.
        sim.drive_with(&failing(|how| matches!(how, Clean::Checkout { .. })));
        assert!(sim.state.ops.is_empty() && sim.disk.is_empty(), "nothing owed: {:?}", sim.state.ops);
    }
}

/// A checkout whose branches git cannot read is said, with git's word.
#[test]
fn a_checkouts_branches_git_cannot_read_are_said() {
    let mut sim = Sim::booted();
    sim.close(disband("1", consent_for_team_1()));
    for _ in 0..30 {
        sim.write_journals();
        sim.apply(|_| true);
        sim.save();
        for effect in sim.owed() {
            let event = match effect {
                Effect::ReadBranches { op, path, .. } => Event::BranchesRead { op, path, result: Err("no reflog".into()) },
                Effect::Clean { op, slot, step, .. } => Event::StepDone { slot, attempt: 0, op, step, result: Ok(()) },
                Effect::Stop { session, .. } => Event::SessionEnded { session },
                _ => continue,
            };
            sim.send(event);
        }
    }
    let warnings = sim.warnings();
    assert!(
        warnings.iter().any(|warning| matches!(warning, Warning::BranchesUnread { path, error, .. } if *path == Dir::new("/wt/kd-app-1") && error == "no reflog")),
        "{warnings:?}"
    );
}

// ---------------------------------------------------------------- the journal and the one answer

#[test]
fn a_failed_first_write_takes_the_entry_back_and_answers_journal_unavailable() {
    let mut sim = Sim::booted();
    let ask = sim.intent(close_agent(2));
    let Some(Effect::WriteJournal { op, attempt, .. }) = sim.owed().into_iter().find(|effect| matches!(effect, Effect::WriteJournal { .. })) else { panic!() };
    sim.send(Event::JournalWritten { op, attempt, result: Err("disk full".into()) });
    assert_eq!(sim.warnings(), [Warning::JournalNotWritten { op, attempt, error: "disk full".into() }]);
    assert_eq!(sim.answer(ask), None, "not before the rollback has ended");
    let Some(Effect::RemoveJournal { attempt, .. }) = sim.owed().into_iter().find(|effect| matches!(effect, Effect::RemoveJournal { .. })) else { panic!("a rollback") };
    sim.send(Event::JournalRemoved { op, attempt, result: Ok(()) });
    assert_eq!(sim.refusal(ask), Some(Refusal::JournalUnavailable));
    assert!(sim.state.ops.is_empty(), "the capture is let go");
    assert!(!sim.state.forgotten.panes.contains(&PaneId(2)));
    let again = sim.intent(close_agent(2));
    assert_eq!(sim.refusal(again), None, "the pane can be closed again");
}

#[test]
fn a_failed_rollback_answers_journal_stuck_and_keeps_the_capture() {
    let mut sim = Sim::booted();
    let ask = sim.intent(close_agent(2));
    let Some(Effect::WriteJournal { op, attempt, .. }) = sim.owed().into_iter().find(|effect| matches!(effect, Effect::WriteJournal { .. })) else { panic!() };
    sim.send(Event::JournalWritten { op, attempt, result: Err("disk full".into()) });
    let Some(Effect::RemoveJournal { attempt, .. }) = sim.owed().into_iter().find(|effect| matches!(effect, Effect::RemoveJournal { .. })) else { panic!() };
    sim.send(Event::JournalRemoved { op, attempt, result: Err("read-only".into()) });
    assert!(sim.warnings().contains(&Warning::JournalNotRemoved { op, error: "read-only".into() }), "{:?}", sim.warnings());
    assert_eq!(sim.refusal(ask), Some(Refusal::JournalStuck));
    let again = sim.intent(close_agent(2));
    assert_eq!(sim.refusal(again), Some(Refusal::AlreadyClosing), "the next launch finishes it");
}

#[test]
fn a_late_result_of_an_old_write_changes_nothing() {
    let mut sim = Sim::booted();
    let ask = sim.intent(close_agent(2));
    let Some(Effect::WriteJournal { op, attempt, .. }) = sim.owed().into_iter().find(|effect| matches!(effect, Effect::WriteJournal { .. })) else { panic!() };
    sim.send(Event::JournalWritten { op, attempt: attempt + 7, result: Ok(()) });
    assert_eq!(sim.answer(ask), None, "another attempt's result is not this one's");
    sim.send(Event::JournalWritten { op, attempt, result: Ok(()) });
    sim.send(Event::JournalWritten { op, attempt, result: Err("late".into()) });
    assert!(matches!(sim.answer(ask), Some(Answer::Accepted { .. })), "answered once, and only once");
}

// ---------------------------------------------------------------- who goes first

#[test]
fn the_first_capture_leads_and_the_next_hears_already_closing_or_busy() {
    let mut sim = Sim::booted();
    sim.close(disband("1", Consent::default()));
    let member = sim.intent(close_agent(1));
    assert_eq!(sim.refusal(member), Some(Refusal::AlreadyClosing));
    let twice = sim.close(disband("1", Consent::default()));
    assert_eq!(sim.refusal(twice), Some(Refusal::AlreadyClosing));
    let restart = sim.intent(sim.restart_request(PaneId(2), RestartMode::Resume));
    assert_eq!(sim.refusal(restart), Some(Refusal::AlreadyClosing));

    let (mut sim, _, _) = fresh_and_running();
    sim.intent(sim.restart_request(PaneId(1), RestartMode::Fresh));
    let suspend = sim.intent(Intent::Suspend { project: test_project_id(), pane: PaneId(1) });
    assert_eq!(sim.refusal(suspend), Some(Refusal::Busy));
}

#[test]
fn a_project_close_joins_a_disband_under_way_and_leaves_its_consent_alone() {
    let mut sim = Sim::booted();
    sim.close(disband("1", consent_for_team_1()));
    sim.write_journals();
    let close = sim.close(Intent::CloseProject { project: test_project_id(), consent: Consent::default() });
    assert_eq!(sim.refusal(close), None, "joined, not refused");
    let ops: Vec<&Op> = sim.state.ops.values().collect();
    let joined = ops.iter().find_map(|op| op.teardown().filter(|t| t.kind == model::Teardown::CloseProject).map(|t| t.joined.clone())).unwrap();
    assert_eq!(joined.len(), 1);
    let disband = ops.iter().find_map(|op| op.teardown().filter(|t| t.kind == model::Teardown::Disband)).unwrap();
    assert_eq!(disband.consent.folders, consent_for_team_1().folders, "its own consent stays");
    assert_eq!(disband.consent.stops, vec![PaneId(1), PaneId(2)]);
    sim.drive();
    assert!(sim.state.world.projects.is_empty());
}

/// A restored close that joined an operation whose entry did not load is not
/// held by it: an operation that is not there is done.
#[test]
fn a_restored_close_is_not_held_by_a_joined_operation_that_did_not_load() {
    let close = Entry {
        op: OpId(10),
        project: test_project_id(),
        work: Work::Close { progress: Default::default(), target: Target::Project, teams: vec![], panes: vec![], consent: Consent::default(), removals: vec![], space: None },
        joined: vec![OpId(5)],
        commands: vec![],
        done: vec![],
    };
    let mut sim = Sim::booted_with(deck(), vec![close]);
    sim.drive();
    assert!(!sim.state.ops.contains_key(&OpId(10)), "the close finished: {:?}", sim.state.ops);
    assert!(sim.state.world.projects.is_empty());
}

#[test]
fn a_close_takes_over_a_creation_and_waits_for_its_git_step() {
    let mut sim = Sim::booted();
    let create = sim.intent(Intent::CreateTeam { project: test_project_id(), team: team("n"), site: Site::New { place: None, base: None, source: from_root() }, draft: draft(), members: vec![] });
    for _ in 0..3 {
        sim.write_journals();
        for effect in sim.owed() {
            if let Effect::Probe { op, path, .. } = effect {
                sim.send(planned(op, path, false));
            }
        }
        sim.apply(|_| true);
        sim.save();
    }
    assert!(matches!(sim.answer(create), Some(Answer::Accepted { .. })));
    let create_op = *sim.state.ops.keys().next().unwrap();
    let ticket = sim
        .owed()
        .into_iter()
        .find_map(|effect| match effect {
            Effect::CreateWorktree { ticket, .. } => Some(ticket),
            _ => None,
        })
        .expect("git is asked to make it");
    let consent = Consent { tickets: vec![create_op], ..Consent::default() };
    let close = sim.close(disband("n", consent));
    assert_eq!(sim.refusal(close), None, "a Close may take over a creation");
    for _ in 0..6 {
        sim.write_journals();
        sim.apply(|_| true);
        sim.save();
    }
    let close_op = *sim.state.ops.keys().last().unwrap();
    assert!(matches!(sim.state.ops[&close_op].teardown().unwrap().phase, TearPhase::Stopping), "it waits for git");
    sim.send(Event::Created { op: create_op, result: Ok(birth()) });
    sim.drive();
    assert!(sim.state.ops.is_empty());
    assert!(!sim.state.world.teams.contains_key(&team("n")));
    // The agreed ticket's checkout and branch go once git is done with them.
    assert!(sim.cleaned.iter().any(|c| matches!(c, Clean::Checkout { ticket: t, .. } if t.same_request(&ticket))), "{:?}", sim.cleaned);
    assert!(sim.cleaned.iter().any(|c| matches!(c, Clean::BranchAt { ticket: t, .. } if t.same_request(&ticket))), "{:?}", sim.cleaned);
}

/// A creation a Close takes over while it is still choosing its place has
/// made nothing — no ticket, nothing on disk: it is refused at once and
/// ends, and the disk's late answer finds nobody (architect, task-884).
#[test]
fn a_creation_taken_over_while_it_chooses_its_place_is_refused_and_ends() {
    let mut sim = Sim::booted();
    let create = sim.intent(Intent::CreateTeam { project: test_project_id(), team: team("n"), site: Site::New { place: None, base: None, source: from_root() }, draft: draft(), members: vec![] });
    let (op, path) = sim
        .owed()
        .into_iter()
        .find_map(|effect| match effect {
            Effect::Probe { op, path, .. } => Some((op, path)),
            _ => None,
        })
        .expect("the disk is asked about the place");
    let close = sim.close(Intent::CloseProject { project: test_project_id(), consent: Consent::default() });
    assert_eq!(sim.refusal(close), None, "the close takes it over");
    assert_eq!(sim.refusal(create), Some(Refusal::TargetLeaving), "answered at once");
    sim.send(planned(op, path, false));
    sim.drive();
    assert!(sim.state.ops.is_empty(), "{:?}", sim.state.ops);
    assert!(sim.state.world.projects.is_empty());
}

/// A failed creation's card proves nothing about its ticket's path: it is
/// not offered, and a consent naming it deletes nothing.
#[test]
fn a_failed_creation_offers_no_folder_to_delete() {
    let mut facts = deck();
    facts.projects[0].teams.push(TeamFacts { common: None, id: team("p"), at: TeamAtFacts::Provisioning { repo: Some(Dir::new("/repo")), base: None, path: Dir::new("/wt/kd-app-5"), branch: Some("kd/app/5".into()) } });
    let mut sim = Sim::booted_with(facts, Vec::new());
    sim.drive();
    assert_eq!(snapshot(&sim.state).teams[&team("p")], TeamPhase::Failed);
    sim.intent(Intent::Retry { project: test_project_id(), team: team("p") });
    applied_unsaved(&mut sim);
    let TeamAt::Creating { op, .. } = sim.state.world.teams[&team("p")].at else { panic!("retry") };
    sim.send(Event::Created { op, result: Err(CreateError::Refused("already a checkout".into())) });
    sim.drive();
    assert_eq!(snapshot(&sim.state).teams[&team("p")], TeamPhase::Failed);
    assert!(sim.disk.is_empty());
    assert!(shown(&sim, &disband("p", Consent::default())).folders.is_empty(), "not offered");
    let forged = Consent { folders: vec![Folder { repo: Dir::new("/repo"), path: Dir::new("/wt/kd-app-5"), branch: Some("kd/app/5".into()), stays: false }], ..Consent::default() };
    sim.close(disband("p", forged));
    sim.drive();
    assert!(!sim.cleaned.iter().any(|clean| matches!(clean, Clean::Checkout { .. } | Clean::BranchAt { .. })), "{:?}", sim.cleaned);
}

/// A taken-over creation hands its checkout to its close: its own entry —
/// the other trace of that checkout — stays until the close's entry on disk
/// carries the folder.
#[test]
fn a_handed_over_checkout_is_on_the_closes_entry_before_the_creations_entry_goes() {
    let mut sim = Sim::booted();
    sim.intent(Intent::CreateTeam { project: test_project_id(), team: team("n"), site: Site::New { place: None, base: None, source: from_root() }, draft: draft(), members: vec![] });
    for _ in 0..3 {
        sim.write_journals();
        for effect in sim.owed() {
            if let Effect::Probe { op, path, .. } = effect {
                sim.send(planned(op, path, false));
            }
        }
        sim.apply(|_| true);
        sim.save();
    }
    let create_op = *sim.state.ops.keys().next().unwrap();
    sim.close(disband("n", Consent { tickets: vec![create_op], ..Consent::default() }));
    for _ in 0..6 {
        sim.write_journals();
        sim.apply(|_| true);
        sim.save();
    }
    let close_op = *sim.state.ops.keys().last().unwrap();
    sim.send(Event::Created { op: create_op, result: Ok(birth()) });
    let removes_creation = |sim: &Sim| sim.owed().iter().any(|effect| matches!(effect, Effect::RemoveJournal { op, .. } if *op == create_op));
    let close_written_with_folder = |sim: &Sim| {
        sim.disk.get(&close_op).is_some_and(|entry| matches!(&entry.work, Work::Close { consent, .. } if !consent.folders.is_empty()))
    };
    assert!(!close_written_with_folder(&sim));
    assert!(!removes_creation(&sim), "the creation's entry stays while the close's is still without the folder");
    sim.write_journals();
    assert!(close_written_with_folder(&sim));
    assert!(removes_creation(&sim), "then it goes");
}

/// Neither consent to a ticket nor the branch at its path identifies the
/// checkout after a crash. Keep both entries through another boot.
#[test]
fn a_restored_close_cannot_claim_a_creation_by_path() {
    let ticket = Ticket { plan: None, birth: None, issue: None, repo: Dir::new("/repo"), path: Dir::new("/wt/kd-app-5"), branch: "kd/app/5".into(), base: None };
    let entry = |op: u64, work: Work| Entry { op: OpId(op), project: test_project_id(), work, joined: vec![], commands: vec![], done: vec![] };
    let entries = || {
        vec![
            entry(5, Work::Create { team: team("n"), ticket: ticket.clone() }),
            entry(
                7,
                Work::Close {
                    progress: Default::default(),
                    target: Target::Team { team: team("n") },
                    teams: vec![team("n")],
                    panes: vec![],
                    consent: Consent { tickets: vec![OpId(5)], ..Consent::default() },
                    removals: vec![],
                    space: Some(Dir::new("/repo")),
                },
            ),
        ]
    };
    let mut disk = entries();
    for _ in 0..2 {
        let mut sim = Sim::booted_with(deck(), disk);
        sim.drive();
        assert!(sim.state.ops[&OpId(5)].owed && sim.state.ops[&OpId(7)].owed);
        assert!(!sim.cleaned.iter().any(|how| matches!(how, Clean::Checkout { .. } | Clean::BranchAt { .. })));
        disk = sim.disk.into_values().collect();
        assert_eq!(disk, entries());
    }
}

/// A crash before the folders were planned does not keep the project
/// closing. Nothing proves the checkout ours: it stays, and is said to.
#[test]
fn a_close_restored_before_its_plan_ends_the_project_and_keeps_an_unproven_checkout() {
    let close = Entry {
        op: OpId(7),
        project: test_project_id(),
        work: Work::Close {
            progress: Default::default(),
            target: Target::Project,
            teams: vec![team("1"), team("r")],
            panes: vec![PaneId(1), PaneId(2), PaneId(3)],
            consent: consent_for_team_1(),
            removals: vec![],
            space: Some(Dir::new("/repo/.git")),
        },
        joined: vec![],
        commands: vec![],
        done: vec![],
    };
    let boot = |deck: DeckFacts, journal: Vec<Entry>| {
        let mut sim = Sim::new(journal);
        let ask = sim.next_ask();
        sim.send(Event::Handshake { ask, deck, load: Load::Loaded, starts: None });
        sim.drive();
        assert!(!sim.cleaned.iter().any(|how| matches!(how, Clean::Checkout { .. } | Clean::BranchAt { .. })), "{:?}", sim.cleaned);
        assert!(sim.state.ops[&OpId(7)].owed, "what stands is owed");
        sim
    };
    let first = boot(deck(), vec![close]);
    assert!(first.state.world.projects.is_empty());
    let failure = snapshot(&first.state).close_failures.unwrap().remove(0);
    assert!(failure.can_resolve);
    assert!(matches!(failure.failures.as_slice(), [CloseGitFailure::Checkout { path, .. }] if *path == Dir::new("/wt/kd-app-1")));

    let disk: Vec<Entry> = first.disk.into_values().collect();
    let next = boot(DeckFacts { projects: vec![] }, disk.clone());
    assert_eq!(next.disk.into_values().collect::<Vec<_>>(), disk, "the debt is kept as it was");
}

/// Git refuses the taken-over creation — the path is another branch's
/// checkout. Nothing proves the folder this ticket's, and it is not deleted.
#[test]
fn a_taken_over_creation_git_refused_hands_its_close_nothing_to_delete() {
    let mut sim = Sim::booted();
    sim.intent(Intent::CreateTeam { project: test_project_id(), team: team("n"), site: Site::New { place: None, base: None, source: from_root() }, draft: draft(), members: vec![] });
    for _ in 0..3 {
        sim.write_journals();
        for effect in sim.owed() {
            if let Effect::Probe { op, path, .. } = effect {
                sim.send(planned(op, path, false));
            }
        }
        sim.apply(|_| true);
        sim.save();
    }
    let create_op = *sim.state.ops.keys().next().unwrap();
    let close = sim.close(disband("n", Consent { tickets: vec![create_op], ..Consent::default() }));
    assert_eq!(sim.refusal(close), None);
    for _ in 0..6 {
        sim.write_journals();
        sim.apply(|_| true);
        sim.save();
    }
    sim.send(Event::Created { op: create_op, result: Err(CreateError::Refused("already checked out as another branch".into())) });
    sim.drive();
    assert!(sim.state.ops.is_empty());
    assert!(
        !sim.cleaned.iter().any(|clean| matches!(clean, Clean::Checkout { .. } | Clean::BranchAt { .. })),
        "the folder may be someone else's: {:?}",
        sim.cleaned
    );
}

/// The consent a Close is held to is what is still on offer: a folder
/// another team took since the dialog asked is not deleted, and that team's
/// session in it is not stopped.
#[test]
fn a_folder_another_team_took_since_the_dialog_asked_is_neither_deleted_nor_emptied() {
    let mut facts = deck();
    facts.projects[0].teams.push(TeamFacts { common: None, id: team("b"), at: TeamAtFacts::Attached { cwd: Dir::new("/wt/kd-app-1"), branch: None } });
    facts.projects[0].panes.push(pane_facts(5, "b"));
    let mut sim = Sim::booted_with(facts, Vec::new());
    sim.drive();
    let theirs = sim.appear(LaunchOwner::Pane { pane: PaneId(5) }, None, Some("/wt/kd-app-1"));
    // What the dialog showed before team b came: team 1's folder, offered.
    let asked = Consent { stops: vec![PaneId(1), PaneId(2)], ..consent_for_team_1() };
    let close = sim.intent(disband("1", asked));
    assert_eq!(sim.refusal(close), None, "narrowed, not refused");
    sim.drive();
    assert!(!sim.state.sessions[&theirs].ended(), "team b's agent keeps running");
    assert!(!sim.cleaned.iter().any(|clean| matches!(clean, Clean::Checkout { .. } | Clean::BranchAt { .. })), "{:?}", sim.cleaned);
    assert!(!sim.state.world.teams.contains_key(&team("1")) && sim.state.world.teams.contains_key(&team("b")));
}

#[test]
fn a_close_takes_over_an_archive() {
    let mut sim = Sim::booted();
    sim.intent(Intent::Archive { project: test_project_id() });
    sim.write_journals();
    let close = sim.close(Intent::CloseProject { project: test_project_id(), consent: Consent::default() });
    assert_eq!(sim.refusal(close), None);
    sim.drive();
    assert!(sim.state.world.projects.is_empty());
    assert!(sim.state.ops.is_empty());
    assert!(sim.cleaned.contains(&Clean::Stores { project: test_project_id() }), "its stores' data goes, by its own name: {:?}", sim.cleaned);
}

/// A Close taking over an archive takes over what the archive was waiting
/// for at the start boundary too: it goes on — and lets go of no slot — only
/// once the boundary has answered for those launches.
#[test]
fn a_close_taking_over_an_archive_waits_for_the_launches_the_archive_took_to_the_boundary() {
    let mut sim = Sim::booted();
    let Answer::Leased { permit } = lease(&mut sim, 1, "/wt/kd-app-1") else { panic!() };
    let Answer::Admitted { attempt } = admit(&mut sim, permit, 1, "/wt/kd-app-1") else { panic!() };
    sim.intent(Intent::Archive { project: test_project_id() });
    for _ in 0..3 {
        sim.write_journals();
        sim.apply(|_| true);
        sim.save();
    }
    let archive = *sim.state.ops.keys().next().unwrap();
    assert!(sim.owed().contains(&Effect::Cancel { op: archive, attempts: vec![attempt] }), "the archive took it: {:?}", sim.owed());
    let close = sim.close(Intent::CloseProject { project: test_project_id(), consent: Consent::default() });
    assert_eq!(sim.refusal(close), None);
    let close_op = *sim.state.ops.keys().last().unwrap();
    for _ in 0..6 {
        sim.write_journals();
        sim.apply(|_| true);
        sim.save();
    }
    assert!(sim.owed().contains(&Effect::Cancel { op: close_op, attempts: vec![attempt] }), "the close waits for the boundary's word: {:?}", sim.owed());
    assert!(sim.pending_matching(|cmd| matches!(cmd, Cmd::Release { .. })).is_empty(), "and lets go of nothing before it");
    sim.send(Event::Cancelled { op: close_op, started: vec![] });
    sim.drive();
    assert!(sim.state.ops.is_empty(), "{:?}", sim.state.ops);
    assert!(sim.state.world.projects.is_empty());
}

/// An archive a Close takes over after its stop ends only once the page has
/// answered what it asked — its slots let go of — even when the Close that
/// took it over never gets its entry on disk.
#[test]
fn an_archive_taken_over_after_its_stop_has_its_panes_let_go_of_though_the_close_fails() {
    let mut sim = Sim::booted();
    let session = sim.appear(LaunchOwner::Pane { pane: PaneId(1) }, None, Some("/wt/kd-app-1"));
    sim.intent(Intent::Archive { project: test_project_id() });
    for _ in 0..6 {
        sim.write_journals();
        if sim.owed().contains(&Effect::Stop { session }) {
            sim.send(Event::SessionEnded { session });
        }
        sim.apply(|cmd| !matches!(cmd, Cmd::Release { .. }));
        sim.save();
    }
    assert_eq!(sim.pending_matching(|cmd| matches!(cmd, Cmd::Release { .. })).len(), 3, "its slots, still to be let go of");
    let close = sim.close(Intent::CloseProject { project: test_project_id(), consent: Consent::default() });
    let close_op = *sim.state.ops.keys().last().unwrap();
    let Some(Effect::WriteJournal { op, attempt, .. }) = sim.owed().into_iter().find(|effect| matches!(effect, Effect::WriteJournal { op, .. } if *op == close_op)) else {
        panic!("the close's first write: {:?}", sim.owed())
    };
    sim.send(Event::JournalWritten { op, attempt, result: Err("disk full".into()) });
    let Some(Effect::RemoveJournal { attempt, .. }) = sim.owed().into_iter().find(|effect| matches!(effect, Effect::RemoveJournal { op, .. } if *op == close_op)) else {
        panic!("a rollback")
    };
    sim.send(Event::JournalRemoved { op, attempt, result: Ok(()) });
    assert_eq!(sim.refusal(close), Some(Refusal::JournalUnavailable));
    sim.drive();
    assert_eq!(released(&sim), vec![(PaneId(1), false), (PaneId(2), false), (PaneId(3), false)]);
}

// ---------------------------------------------------------------- additive operations

#[test]
fn five_seats_in_a_row_land_on_a_team_still_being_created() {
    let mut sim = Sim::booted();
    let create = sim.intent(Intent::CreateTeam { project: test_project_id(), team: team("n"), site: Site::New { place: None, base: None, source: from_root() }, draft: draft(), members: vec![] });
    for _ in 0..3 {
        sim.write_journals();
        for effect in sim.owed() {
            if let Effect::Probe { op, path, .. } = effect {
                sim.send(planned(op, path, false));
            }
        }
        sim.apply(|_| true);
        sim.save();
    }
    assert!(matches!(sim.answer(create), Some(Answer::Accepted { .. })));
    let seats: Vec<AskId> = (0..5).map(|_| sim.intent(seat("n"))).collect();
    sim.drive();
    for ask in seats {
        assert!(matches!(sim.answer(ask), Some(Answer::Accepted { .. })), "{:?}", sim.answer(ask));
    }
    assert_eq!(sim.state.world.members(&team("n")).len(), 5);
}

/// A team whose checkout git failed to make waits for its Retry, and takes
/// members meanwhile: they start once it stands.
#[test]
fn a_team_waiting_for_its_retry_takes_members() {
    let mut sim = Sim::booted();
    sim.intent(Intent::CreateTeam { project: test_project_id(), team: team("n"), site: Site::New { place: None, base: None, source: from_root() }, draft: draft(), members: vec![] });
    applied_unsaved(&mut sim);
    let TeamAt::Creating { op, .. } = sim.state.world.teams[&team("n")].at else { panic!("its checkout is being made") };
    sim.send(Event::Created { op, result: Err(CreateError::Refused("refused".into())) });
    assert_eq!(snapshot(&sim.state).teams[&team("n")], TeamPhase::Failed);
    assert_eq!(snapshot(&sim.state).gates[&team("n")].add_member, None);
    let ask = sim.intent(seat("n"));
    sim.apply(|cmd| matches!(cmd, Cmd::AddPane { .. }));
    assert!(matches!(sim.answer(ask), Some(Answer::Accepted { .. })), "{:?}", sim.answer(ask));
}

/// A fork's own team taken back is forgotten before its row goes: it shows
/// leaving, and takes no member.
#[test]
fn a_forks_own_team_taken_back_shows_leaving_and_takes_no_member() {
    let (mut sim, _op, pane, checkout) = forked_into_its_own_worktree();
    let made = sim.state.world.panes[&pane].team.clone();
    let session = sim.appear(LaunchOwner::Pane { pane }, None, Some(checkout.as_str()));
    sim.send(Event::SessionEnded { session });
    assert!(sim.state.forgotten.teams.contains(&made) && sim.state.world.teams.contains_key(&made), "forgotten, its row not gone yet");
    let shown = snapshot(&sim.state);
    assert_eq!(shown.teams[&made], TeamPhase::Leaving);
    assert_eq!(shown.gates[&made].add_member, Some(Refusal::TargetLeaving));
}

#[test]
fn a_seat_on_a_leaving_or_archived_target_is_refused() {
    let mut sim = Sim::booted();
    sim.close(disband("1", Consent::default()));
    let ask = sim.intent(seat("1"));
    assert_eq!(sim.refusal(ask), Some(Refusal::TargetLeaving));

    let mut sim = Sim::booted();
    sim.intent(Intent::Archive { project: test_project_id() });
    let ask = sim.intent(seat("r"));
    assert_eq!(sim.refusal(ask), Some(Refusal::Archived));
}

#[test]
fn a_relocate_takes_the_member_to_the_named_team_under_the_role_the_person_picked() {
    let mut sim = Sim::booted();
    let ask = sim.intent(Intent::Relocate { project: test_project_id(), pane: PaneId(2), to: team("r"), role: Some("reviewer".into()) });
    sim.apply(|cmd| matches!(cmd, Cmd::MovePane { .. }));
    assert!(matches!(sim.answer(ask), Some(Answer::Accepted { .. })));
    assert!(
        sim.carried.contains(&Cmd::MovePane { assignment_uuid: None, project: test_project_id(), pane: PaneId(2), to: team("r"), role: Some("reviewer".into()) }),
        "the team, and the pick: {:?}",
        sim.carried
    );
}

#[test]
fn a_relocate_with_no_standing_team_to_land_on_is_refused_before_anything_is_asked() {
    for (to, archived, why) in [("r", true, Refusal::Archived), ("gone", false, Refusal::NotFound)] {
        let mut facts = deck();
        facts.projects[0].archived = archived;
        let mut sim = Sim::booted_with(facts, Vec::new());
        sim.drive();
        let (world, carried) = (sim.state.world.clone(), sim.carried.len());
        let ask = sim.intent(Intent::Relocate { project: test_project_id(), pane: PaneId(2), to: team(to), role: None });
        assert_eq!(sim.refusal(ask), Some(why));
        sim.drive();
        assert_eq!(sim.carried.len(), carried, "{to}: nothing is stopped or moved");
        assert_eq!(sim.state.world, world, "{to}: no team is made for it");
    }
}

/// Every door answers but a fork's hook, which never comes back — no answer,
/// no end — and every timer fires, the hook's deadline among them.
fn settle_with_a_hung_hook(sim: &mut Sim) {
    for _ in 0..300 {
        let before = sim.state.clone();
        sim.write_journals();
        for effect in sim.owed() {
            let event = match effect {
                Effect::Probe { op, path, .. } => planned(op, path, false),
                Effect::CreateWorktree { op, .. } => Event::Created { op, result: Ok(birth()) },
                Effect::ReadBranches { op, path, .. } => sim.observed_branches(op, path),
                Effect::Clean { op, slot, step, how, .. } => {
                    if !sim.cleaned.contains(&how) {
                        sim.cleaned.push(how);
                    }
                    Event::StepDone { slot, attempt: 0, op, step, result: Ok(()) }
                }
                Effect::Stop { session, .. } => Event::SessionEnded { session },
                Effect::Cancel { op, .. } => Event::Cancelled { op, started: Vec::new() },
                _ => continue,
            };
            sim.send(event);
        }
        sim.apply(|cmd| !matches!(cmd, Cmd::Fork { .. }));
        sim.save();
        let timers = sim.timers();
        for timer in timers.clone() {
            sim.send(timer);
        }
        if sim.state == before && timers.is_empty() {
            return;
        }
    }
    panic!("the machine never went quiet");
}

fn fork_waiting_for_git() -> (Sim, OpId, Ticket) {
    let mut sim = Sim::booted();
    sim.intent(Intent::Continue {
        project: test_project_id(),
        landing: Landing::NewTeam { team: team("f"), site: Site::New { place: None, base: None, source: from_root() }, draft: draft() },
        source: SessionKey { agent: "claude".into(), session: "s1".into() },
        how: Continuation::Fork,
        member: draft(),
    });
    assert!(!sim.owed().iter().any(|e| matches!(e, Effect::WriteJournal { .. })),
        "a refused probe must never leave a fork entry without a ticket");
    applied_unsaved(&mut sim);
    let TeamAt::Creating { op, ticket } = sim.state.world.teams[&team("f")].at.clone() else { panic!("creating") };
    assert!(sim.owed().iter().any(|e| matches!(e, Effect::CreateWorktree { op: id, ticket: t, .. } if *id == op && t == &ticket)));
    (sim, op, ticket)
}

#[test]
fn a_restored_fork_only_undoes_its_recorded_attempt_and_never_repeats_a_completed_checkout() {
    let (mut sim, op, mut ticket) = fork_waiting_for_git();
    sim.flush_journals();
    let interrupted = sim.disk[&op].clone();
    ticket.birth = Some(birth());
    let receipt = crate::domain::journal::Receipt { op, project: test_project_id(), team: team("f"), ticket: ticket.clone() };
    let restore = |entry, proof| {
        let mut next = Sim::new(vec![entry]);
        next.state.receipts.push(proof);
        next.send(Event::Handshake { ask: AskId(1), deck: deck(), load: Load::Loaded, starts: None });
        assert!(!next.owed().iter().any(|e| matches!(e, Effect::CreateWorktree { .. })));
        next
    };
    let mut foreign = receipt.clone();
    foreign.team = team("other");
    let mut held = restore(interrupted.clone(), foreign);
    held.drive();
    assert_eq!(held.disk[&op], interrupted);
    let mut undo = restore(interrupted, receipt.clone());
    undo.drive_with(&failing(|how| matches!(how, Clean::BranchAt { .. })));
    assert!(removed(&undo, &ticket));
    let entry = undo.disk[&op].clone();
    assert!(entry.done.contains(&Step::Checkout { path: ticket.path.clone() }));
    let mut next = restore(entry, receipt.clone());
    next.keep_entries = true;
    next.drive();
    assert!(!removed(&next, &ticket));
    assert!(next.cleaned.iter().any(|c| matches!(c, Clean::BranchAt { ticket: t, .. } if **t == ticket)));
    // A crash before the receipt goes: only that is left to do.
    let mut last = restore(next.disk[&op].clone(), receipt);
    last.drive();
    assert!(!last.cleaned.iter().any(|c| matches!(c, Clean::Checkout { .. } | Clean::BranchAt { .. })));
    assert!(last.disk.is_empty() && last.state.receipts.is_empty());
}

/// An existing checkout belongs to neither a refused fork nor its hook.
#[test]
fn a_fork_refused_by_git_never_undoes_the_existing_checkout() {
    let (mut sim, op, ticket) = fork_waiting_for_git();
    let other = sim.appear(LaunchOwner::Plugin { plugin: "run".into(), project: test_project_id() }, None, Some(ticket.path.as_str()));
    sim.send(Event::Created { op, result: Err(CreateError::Refused("already a checkout".into())) });
    assert!(!sim.owed().contains(&Effect::Stop { session: other }));
    sim.drive();
    assert!(!sim.cleaned.iter().any(|how| matches!(how, Clean::Checkout { .. } | Clean::BranchAt { .. })));
    assert!(sim.disk.is_empty() && !sim.state.world.teams.contains_key(&team("f")));
}

/// A Close already waiting for a fork must hear that the checkout
/// is unresolved. The fork alone keeps its claim across a restart.
#[test]
fn a_close_queued_behind_an_uncertain_fork_gets_an_answer() {
    let (mut sim, op, ticket) = fork_waiting_for_git();
    sim.intent(Intent::CreateTeam { project: test_project_id(), team: team("n"), site: Site::New { place: None, base: None, source: from_root() }, draft: draft(), members: vec![] });
    applied_unsaved(&mut sim);
    sim.save();
    let TeamAt::Creating { op: parallel, ticket: made } = sim.state.world.teams[&team("n")].at.clone() else { panic!("creating") };
    let other = sim.appear(LaunchOwner::Plugin { plugin: "run".into(), project: test_project_id() }, None, Some(ticket.path.as_str()));
    let close = sim.close(close_project());
    assert_eq!(sim.answer(close), None);
    // Git finishes another team's checkout before the Close knows
    // whether it can take over. Its success still belongs to that team.
    sim.send(Event::Created { op: parallel, result: Ok(birth()) });
    let issue = crate::domain::journal::CreationIssue::Metadata;
    sim.send(Event::Created { op, result: Err(CreateError::Uncertain { issue, reason: "metadata".into() }) });
    sim.flush_journals();
    assert!(sim.owed().is_empty());
    sim.drive();
    assert_eq!(sim.refusal(close), Some(Refusal::Busy));
    assert!(sim.state.sessions.open().contains_key(&other));
    assert!(matches!(lease(&mut sim, 3, "/repo"), Answer::Leased { .. }));

    let source = crate::domain::command::TeamSource {
        folder_id: "root".into(),
        registration: Some(crate::domain::doors::LinkedKey { checkout: "1:3".into(), admin: "1:4".into() }),
    };
    let settle = Cmd::SettleTeam { project: test_project_id(), team: team("n"), cwd: made.path.clone(), branch: Some(made.branch.clone()), source: Some(source) };
    assert_eq!(sim.carried.iter().filter(|cmd| **cmd == settle).count(), 1);
    let mut facts = deck();
    facts.projects[0].teams.push(TeamFacts { common: None, id: team("n"), at: TeamAtFacts::Attached { cwd: made.path, branch: Some(made.branch) } });
    let at = TeamAtFacts::Provisioning {
        repo: Some(ticket.repo.clone()), path: ticket.path.clone(), branch: Some(ticket.branch.clone()), base: ticket.base.clone(),
    };
    facts.projects[0].teams.push(TeamFacts { common: None, id: team("f"), at });
    let Work::Fork { pane, .. } = sim.disk[&op].work else { panic!("fork") };
    facts.projects[0].panes.push(pane_facts(pane.0, "f"));
    let mut next = Sim::booted_with(facts, sim.disk.values().cloned().collect());
    assert!(!next.owed().iter().any(|effect| matches!(effect, Effect::CreateWorktree { .. })));
    next.drive();
    assert!(!next.carried.contains(&settle));
    let expected = Ticket { issue: Some(issue), ..ticket };
    for run in [&sim, &next] {
        assert!(matches!(&run.disk[&op].work, Work::Fork { ticket: Some(kept), .. } if kept == &expected));
        for intent in [close_project(), Intent::Archive { project: test_project_id() }] {
            assert_eq!(super::queries::preview(&run.state, &intent).refusal, Some(Refusal::Busy));
        }
        assert_eq!(snapshot(&run.state).teams[&team("f")], TeamPhase::Owed);
        assert_eq!(snapshot(&run.state).teams[&team("n")], TeamPhase::Live);
        assert!(run.owed().is_empty() && run.pending().is_empty());
        assert!(!run.cleaned.iter().any(|how| matches!(how, Clean::Checkout { .. } | Clean::BranchAt { .. })));
    }
    assert!(matches!(lease(&mut next, 3, "/repo"), Answer::Leased { .. }));
}

/// A lost add result is neither a failed attempt to undo nor permission
/// for a waiting Close to claim the checkout. The ticket survives both.
#[test]
fn an_uncertain_add_stays_owed_after_close_and_restart() {
    let mut sim = Sim::booted();
    sim.intent(Intent::CreateTeam { project: test_project_id(), team: team("n"), site: Site::New { place: None, base: None, source: from_root() }, draft: draft(), members: vec![] });
    applied_unsaved(&mut sim);
    let TeamAt::Creating { op, ticket } = sim.state.world.teams[&team("n")].at.clone() else { panic!("creating") };
    sim.close(disband("n", Consent { tickets: vec![op], ..Consent::default() }));
    let issue = crate::domain::journal::CreationIssue::Metadata;
    sim.send(Event::Created { op, result: Err(CreateError::Uncertain { issue, reason: "metadata".into() }) });
    sim.drive();
    assert!(sim.state.ops[&op].owed);
    assert!(!sim.cleaned.iter().any(|how| matches!(how, Clean::Checkout { .. } | Clean::BranchAt { .. })));
    let expected = Ticket { issue: Some(issue), ..ticket };
    assert!(matches!(&sim.disk[&op].work, Work::Create { ticket: kept, .. } if kept == &expected));
    let mut next = Sim::booted_with(deck(), sim.disk.into_values().collect());
    next.drive();
    assert!(next.state.ops[&op].owed);
    assert!(matches!(&next.disk[&op].work, Work::Create { ticket: kept, .. } if kept == &expected));
    assert!(!next.cleaned.iter().any(|how| matches!(how, Clean::Checkout { .. } | Clean::BranchAt { .. })));
}

/// A fork onto a team made for it in a new worktree, its hook hung past its
/// deadline: the fork's op, and the ticket of its checkout.
fn a_worktree_fork_with_a_hung_hook() -> (Sim, OpId, crate::domain::journal::Ticket) {
    let mut sim = Sim::booted();
    sim.intent(Intent::Continue {
        project: test_project_id(),
        landing: Landing::NewTeam { team: team("f"), site: Site::New { place: None, base: None, source: from_root() }, draft: draft() },
        source: SessionKey { agent: "claude".into(), session: "s1".into() },
        how: Continuation::Fork,
        member: draft(),
    });
    settle_with_a_hung_hook(&mut sim);
    let (op, ticket) = sim
        .state
        .ops
        .iter()
        .find_map(|(&id, op)| match &op.kind {
            Kind::Fork(fork) if fork.expired && fork.hook_outstanding() => fork.create.as_ref().and_then(|create| create.ticket.clone()).map(|ticket| (id, ticket)),
            _ => None,
        })
        .expect("a fork taken back by its deadline, its hook still out");
    (sim, op, ticket)
}

fn removed(sim: &Sim, ticket: &crate::domain::journal::Ticket) -> bool {
    sim.cleaned.iter().any(|c| matches!(c, Clean::Checkout { ticket: t, .. } if t.same_request(ticket)))
}

/// `close` with the consent its dialog sends: everything it offers to
/// delete, ticked — the fork's checkout among it — or nothing.
fn consented(sim: &Sim, mut close: Intent, ticket: &crate::domain::journal::Ticket, ticked: bool) -> Intent {
    let consent = if ticked {
        let offer = super::queries::preview(&sim.state, &close);
        assert!(offer.folders.iter().any(|folder| folder.path == ticket.path), "the fork's checkout is not offered: {:?}", offer.folders);
        Consent { folders: offer.folders, tickets: offer.creations, ..Consent::default() }
    } else {
        Consent::default()
    };
    if let Intent::CloseAgent { consent: asked, .. } | Intent::Disband { consent: asked, .. } | Intent::CloseProject { consent: asked, .. } = &mut close {
        *asked = consent;
    }
    close
}

/// The pane of the fork `op`.
fn fork_pane(sim: &Sim, op: OpId) -> PaneId {
    match &sim.state.ops[&op].kind {
        Kind::Fork(fork) => fork.pane,
        other => panic!("not a fork: {other:?}"),
    }
}

#[test]
fn a_close_takes_over_a_worktree_fork_whose_hook_hangs_past_its_deadline() {
    for ticked in [true, false] {
        let (mut sim, fork, ticket) = a_worktree_fork_with_a_hung_hook();
        let close = consented(&sim, Intent::CloseProject { project: test_project_id(), consent: Consent::default() }, &ticket, ticked);
        let closing = sim.close(close);
        settle_with_a_hung_hook(&mut sim);
        assert!(matches!(sim.answer(closing), Some(Answer::Accepted { .. })), "ticked {ticked}: {:?}", sim.answer(closing));
        // The Close ends without waiting for the hook; the fork waits for it
        // alone. The checkout went by the consent.
        assert!(!sim.state.ops.values().any(|op| matches!(op.kind, Kind::Teardown(_))), "ticked {ticked}: the Close is still under way");
        assert!(sim.state.ops.contains_key(&fork), "ticked {ticked}: the fork ended before its hook");
        assert_eq!(removed(&sim, &ticket), ticked, "ticked {ticked}: the checkout goes by the consent");
        // The hook comes back at last: the fork ends, taking back nothing the
        // Close kept.
        sim.send(Event::HookEnded { op: fork });
        sim.drive();
        assert!(!sim.state.ops.contains_key(&fork), "ticked {ticked}: the fork never ended");
        assert_eq!(removed(&sim, &ticket), ticked, "ticked {ticked}: the fork took back what the Close kept");
    }
}

#[test]
fn a_checkout_a_close_kept_stays_when_the_fork_it_took_over_is_restored() {
    // The Close is over; the fork still waits for its hook when the app goes.
    let (mut sim, _, ticket) = a_worktree_fork_with_a_hung_hook();
    sim.close(Intent::CloseProject { project: test_project_id(), consent: Consent::default() });
    settle_with_a_hung_hook(&mut sim);
    assert!(!sim.state.ops.values().any(|op| matches!(op.kind, Kind::Teardown(_))), "the Close is still under way");
    let journal: Vec<Entry> = sim.disk.values().cloned().collect();
    assert_eq!(journal.len(), 1, "only the fork's entry is left: {journal:?}");
    // The next launch: the project is gone, and its Close's entry with it.
    let mut again = Sim::booted_with(DeckFacts { projects: Vec::new() }, journal);
    again.drive();
    assert!(!removed(&again, &ticket), "the restored fork took back the checkout the person kept");
}

#[test]
fn a_narrower_close_over_a_fork_whose_hook_hangs_decides_its_checkout_by_its_consent() {
    // The checkout goes with the fork's pane to whichever Close has it: a
    // Disband of its team, ticked or not, and its agent's Close, which offers
    // no folder. Decided at the close; the fork's undo, once its hook ends,
    // takes nothing back.
    for (what, ticked) in [("a disband", true), ("a disband", false), ("its agent's close", false)] {
        let (mut sim, fork, ticket) = a_worktree_fork_with_a_hung_hook();
        let close = match what {
            "a disband" => Intent::Disband { project: test_project_id(), team: team("f"), consent: Consent::default() },
            _ => Intent::CloseAgent { project: test_project_id(), pane: fork_pane(&sim, fork), consent: Consent::default() },
        };
        let close = consented(&sim, close, &ticket, ticked);
        let closing = sim.close(close);
        settle_with_a_hung_hook(&mut sim);
        let case = format!("{what}, ticked {ticked}");
        assert!(matches!(sim.answer(closing), Some(Answer::Accepted { .. })), "{case}: {:?}", sim.answer(closing));
        assert!(!sim.state.ops.values().any(|op| matches!(op.kind, Kind::Teardown(_))), "{case}: the Close is still under way");
        assert_eq!(removed(&sim, &ticket), ticked, "{case}: the checkout at the close");
        sim.send(Event::HookEnded { op: fork });
        sim.drive();
        assert!(!sim.state.ops.contains_key(&fork), "{case}: the fork never ended");
        assert_eq!(removed(&sim, &ticket), ticked, "{case}: the checkout once the hook ends");
    }
}

#[test]
fn a_fork_restored_beside_the_close_that_took_it_over_leaves_the_checkout_to_that_close() {
    // The launch died once the Close's entry was written, before the
    // fork's own entry dropped the ticket — the project's Close, or its
    // agent's own.
    for whose in ["the project's", "its agent's"] {
        let (mut sim, fork, ticket) = a_worktree_fork_with_a_hung_hook();
        let naming = sim.disk[&fork].clone();
        let close = match whose {
            "the project's" => Intent::CloseProject { project: test_project_id(), consent: Consent::default() },
            _ => Intent::CloseAgent { project: test_project_id(), pane: fork_pane(&sim, fork), consent: Consent::default() },
        };
        sim.close(close);
        sim.write_journals();
        assert!(sim.disk.values().any(|entry| matches!(entry.work, Work::Close { .. })), "{whose}: the Close's entry is not on disk");
        sim.disk.insert(fork, naming);
        let journal: Vec<Entry> = sim.disk.values().cloned().collect();
        let mut again = Sim::new(journal);
        again.state.receipts = sim.state.receipts.clone();
        again.send(Event::Handshake { ask: AskId(1), deck: deck(), load: Load::Loaded, starts: None });
        again.drive();
        assert!(!removed(&again, &ticket), "{whose}: the restored fork took back the checkout its Close kept");
    }
}

/// Where a project is when something is asked to be made or landed in it.
#[derive(Clone, Copy, Debug)]
enum Away {
    Archived,
    Archiving,
    Closing,
}

impl Away {
    /// The project's own command left unanswered, so it stays where it is.
    fn holds(self, cmd: &Cmd) -> bool {
        match self {
            Away::Archived => false,
            Away::Archiving => matches!(cmd, Cmd::SettleArchive { .. }),
            Away::Closing => matches!(cmd, Cmd::RemoveProject { .. }),
        }
    }

    /// Every command answered but the one it holds, every timer fired, until
    /// nothing moves.
    fn settle(self, sim: &mut Sim) {
        for _ in 0..300 {
            let moved = sim.round_answering(&|_| Ok(()), &|cmd| !self.holds(cmd));
            let timers = sim.timers();
            for timer in timers.clone() {
                sim.send(timer);
            }
            if !moved && timers.is_empty() {
                return;
            }
        }
        panic!("the machine never went quiet");
    }

    /// The booted world — with a team at its root or without one, a team
    /// whose creation failed, a suspended agent — its project put here.
    fn world(self, root_team: bool) -> Sim {
        let mut facts = start_deck();
        let mut starts = root_facts();
        if !root_team {
            facts.projects[0].teams.retain(|row| row.id != team("r"));
            facts.projects[0].panes.retain(|row| row.team != team("r"));
            starts.panes.remove(&PaneId(3));
        }
        // Saved as still being made, with no entry: it boots failed.
        facts.projects[0].teams.push(TeamFacts { common: None, id: team("p"), at: TeamAtFacts::Provisioning { repo: Some(Dir::new("/repo")), base: None, path: Dir::new("/wt/kd-app-5"), branch: Some("kd/app/5".into()) } });
        facts.projects[0].panes[1].suspended = true;
        starts.panes.get_mut(&PaneId(2)).unwrap().idle = StartIdle::Suspended { at: "1".into() };
        let mut sim = Sim::starting_with(facts, starts);
        match self {
            Away::Archived | Away::Archiving => {
                sim.intent(Intent::Archive { project: test_project_id() });
            }
            Away::Closing => {
                sim.close(Intent::CloseProject { project: test_project_id(), consent: Consent::default() });
            }
        }
        self.settle(&mut sim);
        assert!(self.stands_in(&sim), "the project is not {self:?}");
        assert!(sim.state.world.panes.get(&PaneId(2)).is_some_and(|row| row.suspended), "the agent a resume asks for is not suspended");
        sim
    }

    /// The project is where this says: a setup that drifted would refuse
    /// everything for a project that is simply gone.
    fn stands_in(self, sim: &Sim) -> bool {
        let archive = sim.state.ops.values().any(|op| matches!(&op.kind, Kind::Teardown(teardown) if teardown.kind == crate::domain::model::Teardown::Archive));
        match self {
            Away::Archived => sim.state.world.projects.get(&test_project_id()).is_some_and(|row| row.archived) && sim.state.ops.is_empty(),
            Away::Archiving => archive,
            Away::Closing => sim.state.world.projects.contains_key(&test_project_id()) && sim.state.ops.values().any(|op| op.closing()),
        }
    }
}

fn history_landing(name: &str, cwd: &str) -> Landing {
    Landing::History { team: team(name), read: Box::new(history::ResumeRead {
        project: test_project_id(), instance: "ws-a#1".into(), cwd: cwd.into(), records: vec![],
        supports_resume: true, busy_outside: false, dir_present: true,
    }) }
}

fn resume_history() -> Intent {
    Intent::Continue {
        project: test_project_id(), landing: history_landing("1", "/wt/kd-app-1"), source: conversation(),
        how: Continuation::Resume, member: draft(),
    }
}

#[test]
fn a_resume_without_a_saved_directory_neither_seats_a_member_nor_creates_a_team_or_worktree() {
    let mut sim = Sim::starting(root_facts());
    for landing in [
        Landing::Team { team: team("1") },
        Landing::NewTeam { team: team("n"), site: Site::New { place: None, base: None, source: from_root() }, draft: draft() },
    ] {
        let ask = sim.intent(Intent::Continue { project: test_project_id(), landing, source: conversation(), how: Continuation::Resume, member: draft() });
        assert_eq!(sim.refusal(ask), Some(Refusal::Changed));
        assert!(sim.state.ops.is_empty() && sim.pending().is_empty() && sim.disk.is_empty());
    }
}

/// Every intent that makes something in a project, or lands something
/// there.
fn making_intents() -> Vec<(&'static str, Intent)> {
    let source = || SessionKey { agent: "claude".into(), session: "s1".into() };
    let new_team = |id: &str| Landing::NewTeam { team: team(id), site: Site::New { place: None, base: None, source: from_root() }, draft: draft() };
    let create = |site: Site| Intent::CreateTeam { project: test_project_id(), team: team("n1"), site, draft: draft(), members: vec![draft()] };
    let continued = |landing: Landing, how: Continuation| Intent::Continue { project: test_project_id(), landing, source: source(), how, member: draft() };
    vec![
        ("a team at the root", create(in_root())),
        ("a team in a new worktree", create(Site::New { place: None, base: None, source: from_root() })),
        ("a seat on a team", Intent::Seat { project: test_project_id(), team: team("1"), member: draft() }),
        ("a resume onto a team", resume_history()),
        ("a fork onto a team", continued(Landing::Team { team: team("1") }, Continuation::Fork)),
        ("a fork onto a new team", continued(new_team("n3"), Continuation::Fork)),
        ("a start fresh", Intent::Relocate { project: test_project_id(), pane: PaneId(1), to: team("1"), role: None }),
        ("a restart", Intent::Restart { project: test_project_id(), target: stale_restart(), pane: PaneId(1), mode: RestartMode::Resume }),
        ("a suspend", Intent::Suspend { project: test_project_id(), pane: PaneId(1) }),
        ("a retry of a team whose creation failed", Intent::Retry { project: test_project_id(), team: team("p") }),
        ("a resume of a suspended agent", Intent::Resume { project: test_project_id(), pane: PaneId(2) }),
    ]
}

#[test]
fn nothing_is_made_or_landed_in_a_project_archived_being_archived_or_being_closed() {
    // Each arm of the intents asks of the project in its own words: an arm
    // that forgets to is the defect this holds against, whichever arm it is.
    for away in [Away::Archived, Away::Archiving, Away::Closing] {
        for root_team in [true, false] {
            for (what, intent) in making_intents() {
                let mut sim = away.world(root_team);
                let (teams, panes) = (sim.state.world.teams.len(), sim.state.world.panes.len());
                let resume = matches!(&intent, Intent::Continue { how: Continuation::Resume, .. });
                let ask = sim.intent(intent);
                away.settle(&mut sim);
                let case = format!("{what}, {away:?}, a root team: {root_team}");
                // Refused for where the project stands — never as unknown.
                let refusal = sim.refusal(ask);
                if resume {
                    let expected = match away {
                        Away::Archived | Away::Archiving => Refusal::Archived,
                        Away::Closing => Refusal::TargetLeaving,
                    };
                    assert_eq!(refusal, Some(expected), "{case}");
                } else {
                    assert!(matches!(refusal, Some(Refusal::Archived | Refusal::Busy | Refusal::TargetLeaving | Refusal::AlreadyClosing)), "{case}: {refusal:?}");
                }
                assert_eq!((sim.state.world.teams.len(), sim.state.world.panes.len()), (teams, panes), "{case}: nothing is made");
            }
        }
    }
}

#[test]
fn a_seat_the_role_rule_refuses_hears_the_owners_own_kind() {
    let mut sim = Sim::booted();
    let ask = sim.intent(seat("1"));
    sim.reply(|cmd| matches!(cmd, Cmd::AddPane { .. }), Outcome::Rejected { why: why("role") });
    assert_eq!(sim.refusal(ask), Some(Refusal::Rejected { why: why("role") }));
    assert_eq!(sim.state.world.members(&team("1")).len(), 2, "no pane was added");
    sim.drive();
    assert!(sim.state.ops.is_empty());
}

/// An older page answers a seat «applied», naming no one: it is seated all
/// the same, and durable once a deck at its revision is saved.
#[test]
fn a_seat_an_older_page_answers_applied_is_taken_as_seated() {
    let mut sim = Sim::booted();
    let ask = sim.intent(seat("1"));
    sim.reply(|cmd| matches!(cmd, Cmd::AddPane { .. }), Outcome::Applied { revision: Some(Revision(1)) });
    assert!(matches!(sim.answer(ask), Some(Answer::Accepted { .. })), "{:?}", sim.answer(ask));
    assert_eq!(sim.state.world.members(&team("1")).len(), 3, "the pane is on the team");
    assert!(!sim.state.ops.is_empty(), "not durable before the save");
    sim.revision = 1;
    sim.save();
    sim.drive();
    assert!(sim.state.ops.is_empty());
}

#[test]
fn a_close_queues_behind_a_seat_begun_before_it_and_takes_the_seated_pane() {
    let mut sim = Sim::booted();
    let seat_ask = sim.intent(seat("1"));
    let close = sim.close(disband("1", Consent::default()));
    // The close holds the team at once: nothing new lands on it.
    let late = sim.intent(seat("1"));
    assert_eq!(sim.refusal(late), Some(Refusal::TargetLeaving));
    // But it takes no step while the seat is out.
    assert!(!sim.owed().iter().any(|effect| matches!(effect, Effect::WriteJournal { .. })), "no entry yet");
    assert!(!sim.state.forgotten.teams.contains(&team("1")));
    // Applied is not enough: the close waits for it on disk.
    sim.apply(|cmd| matches!(cmd, Cmd::AddPane { .. }));
    assert!(matches!(sim.answer(seat_ask), Some(Answer::Accepted { .. })));
    assert!(!sim.owed().iter().any(|effect| matches!(effect, Effect::WriteJournal { .. })), "applied, not yet saved");
    sim.save();
    let entry = sim.owed().into_iter().find_map(|effect| match effect {
        Effect::WriteJournal { entry, .. } => Some(entry),
        _ => None,
    });
    let Some(entry) = entry else { panic!("the entry, now: {:?}", sim.owed()) };
    let Work::Close { panes, .. } = &entry.work else { panic!() };
    assert_eq!(panes.len(), 3, "the seated pane is in the final membership: {panes:?}");
    sim.drive();
    assert!(matches!(sim.answer(close), Some(Answer::Accepted { .. })));
}

#[test]
fn a_close_after_a_rejected_seat_keeps_the_old_membership_without_waiting_for_a_save() {
    let mut sim = Sim::booted();
    sim.intent(seat("1"));
    sim.close(disband("1", Consent::default()));
    sim.reply(|cmd| matches!(cmd, Cmd::AddPane { .. }), Outcome::Rejected { why: why("role") });
    let entry = sim.owed().into_iter().find_map(|effect| match effect {
        Effect::WriteJournal { entry, .. } => Some(entry),
        _ => None,
    });
    let Some(entry) = entry else { panic!("the entry without a save: {:?}", sim.owed()) };
    let Work::Close { panes, .. } = &entry.work else { panic!() };
    assert_eq!(panes, &vec![PaneId(1), PaneId(2)]);
}

/// What a Close dialog previewed is what the person agreed to end.
fn shown(sim: &Sim, intent: &Intent) -> super::queries::Preview {
    super::queries::preview(&sim.state, intent)
}

#[test]
fn a_seat_or_relocate_after_the_dialog_asked_needs_a_new_confirmation() {
    // A member is seated on team 1 after its disband was previewed.
    let mut sim = Sim::booted();
    let asked = shown(&sim, &disband("1", Consent::default())).stops;
    assert_eq!(asked, vec![PaneId(1), PaneId(2)]);
    sim.intent(seat("1"));
    let stale = sim.intent(disband("1", Consent { stops: asked, ..Consent::default() }));
    assert_eq!(sim.refusal(stale), Some(Refusal::Changed));
    assert!(sim.state.ops.values().all(|op| op.teardown().is_none()), "nothing was taken");
    // Asked again, the new preview shows the member still landing, and it goes.
    assert_eq!(shown(&sim, &disband("1", Consent::default())).stops.len(), 3);
    let again = sim.close(disband("1", Consent::default()));
    assert_eq!(sim.refusal(again), None);

    // A member is moved onto the root team while the root's disband is asked.
    let mut sim = Sim::booted();
    let asked = shown(&sim, &disband("r", Consent::default())).stops;
    sim.intent(Intent::Relocate { project: test_project_id(), pane: PaneId(2), to: team("r"), role: None });
    let stale = sim.intent(disband("r", Consent { stops: asked, ..Consent::default() }));
    assert_eq!(sim.refusal(stale), Some(Refusal::Changed));

    // The same for a whole project's close.
    let mut sim = Sim::booted();
    let whole = Intent::CloseProject { project: test_project_id(), consent: Consent::default() };
    let asked = shown(&sim, &whole).stops;
    sim.intent(seat("r"));
    let stale = sim.intent(Intent::CloseProject { project: test_project_id(), consent: Consent { stops: asked, ..Consent::default() } });
    assert_eq!(sim.refusal(stale), Some(Refusal::Changed));
}

#[test]
fn a_member_that_left_since_the_dialog_asked_only_narrows_the_close() {
    let mut sim = Sim::booted();
    let asked = shown(&sim, &disband("1", Consent::default())).stops;
    sim.close(close_agent(2));
    sim.drive();
    assert_eq!(sim.state.world.members(&team("1")), vec![PaneId(1)]);
    let close = sim.intent(disband("1", Consent { stops: asked, ..consent_for_team_1() }));
    assert_eq!(sim.refusal(close), None);
    sim.drive();
    assert!(!sim.state.world.teams.contains_key(&team("1")));
    assert!(sim.cleaned.iter().any(|clean| matches!(clean, Clean::Checkout { .. })), "its agreed folder goes: {:?}", sim.cleaned);
}

#[test]
fn a_worktree_offered_since_the_dialog_asked_asks_again_only_when_deleting_was_agreed() {
    let mut sim = Sim::booted();
    let whole = Intent::CloseProject { project: test_project_id(), consent: Consent::default() };
    let asked = shown(&sim, &whole);
    let agreed = Consent { stops: asked.stops.clone(), folders: asked.folders.clone(), tickets: asked.creations.clone() };
    assert!(!agreed.folders.is_empty());
    // A new team's worktree starts being made after the dialog asked.
    sim.intent(Intent::CreateTeam { project: test_project_id(), team: team("n"), site: Site::New { place: None, base: None, source: from_root() }, draft: draft(), members: vec![] });
    for _ in 0..3 {
        sim.write_journals();
        for effect in sim.owed() {
            if let Effect::Probe { op, path, .. } = effect {
                sim.send(planned(op, path, false));
            }
        }
        sim.apply(|_| true);
        sim.save();
    }
    assert_eq!(shown(&sim, &whole).creations.len(), 1, "the dialog would now offer it");

    let stale = sim.intent(Intent::CloseProject { project: test_project_id(), consent: agreed });
    assert_eq!(sim.refusal(stale), Some(Refusal::Changed), "deleting what it showed would leave what it did not");
    // Keeping every folder, it deletes nothing it did not show: it goes.
    let kept = sim.intent(Intent::CloseProject { project: test_project_id(), consent: Consent { stops: asked.stops, ..Consent::default() } });
    assert_eq!(sim.refusal(kept), None);
}

// ---------------------------------------------------------------- commands and their answers

#[test]
fn a_command_leaves_only_on_its_own_answer_and_a_deck_command_only_once_it_is_saved() {
    let mut sim = Sim::booted();
    sim.intent(close_agent(2));
    sim.intent(close_agent(3));
    sim.write_journals();
    let retires = sim.pending_matching(|cmd| matches!(cmd, Cmd::Retire { .. }));
    assert_eq!(retires.len(), 2);
    assert_ne!(retires[0].id, retires[1].id, "two of one kind, two names");
    sim.send(Event::Answered { id: retires[0].id, outcome: Outcome::Applied { revision: None } });
    let left = sim.pending_matching(|cmd| matches!(cmd, Cmd::Retire { .. }));
    assert_eq!(left.iter().map(|command| command.id).collect::<Vec<_>>(), [retires[1].id], "the answer closed its own command only");
    sim.send(Event::Answered { id: retires[1].id, outcome: Outcome::Applied { revision: None } });
    let removes = sim.pending_matching(|cmd| matches!(cmd, Cmd::RemovePane { .. }));
    // Saved before it is answered, then answered at that revision: settled.
    sim.send(Event::DeckSaved { revision: Revision(9) });
    sim.send(Event::Answered { id: removes[0].id, outcome: Outcome::Applied { revision: Some(Revision(8)) } });
    // Answered past the saved revision: stays until a save reaches it.
    sim.send(Event::Answered { id: removes[1].id, outcome: Outcome::Applied { revision: Some(Revision(12)) } });
    let pending: Vec<_> = sim.pending_matching(|cmd| matches!(cmd, Cmd::RemovePane { .. })).iter().map(|command| command.id).collect();
    assert_eq!(pending, [removes[1].id]);
    sim.send(Event::DeckSaved { revision: Revision(13) });
    assert!(sim.pending_matching(|cmd| matches!(cmd, Cmd::RemovePane { .. })).is_empty(), "a later save covers an earlier revision");
}

#[test]
fn an_answer_to_a_command_that_is_gone_changes_nothing() {
    let mut sim = Sim::booted();
    let before = sim.state.clone();
    sim.send(Event::Answered { id: CommandId { op: OpId(99), index: 0 }, outcome: Outcome::Applied { revision: None } });
    assert_eq!(sim.state, before);
}

// ---------------------------------------------------------------- launches

fn lease(sim: &mut Sim, pane: u64, dir: &str) -> Answer {
    let ask = sim.next_ask();
    sim.send(Event::Lease { ask, lease: LeaseAsk::Launch { project: test_project_id(), owner: LaunchOwner::Pane { pane: PaneId(pane) }, dir: Some(Dir::new(dir)) } });
    sim.answer(ask).expect("an answer")
}

fn admit(sim: &mut Sim, permit: PermitId, pane: u64, dir: &str) -> Answer {
    let ask = sim.next_ask();
    sim.send(Event::Admit { ask, permit, owner: LaunchOwner::Pane { pane: PaneId(pane) }, dir: Some(Dir::new(dir)) });
    sim.answer(ask).expect("an answer")
}

#[test]
fn one_permit_admits_exactly_one_launch_and_only_for_its_owner_and_target() {
    let mut sim = Sim::booted();
    let Answer::Leased { permit } = lease(&mut sim, 1, "/wt/kd-app-1") else { panic!() };
    assert_eq!(admit(&mut sim, permit, 2, "/wt/kd-app-1"), Answer::refused(Refusal::NotFound), "another owner");
    assert_eq!(admit(&mut sim, permit, 1, "/repo"), Answer::refused(Refusal::NotFound), "another target");
    assert!(matches!(admit(&mut sim, permit, 1, "/wt/kd-app-1"), Answer::Admitted { .. }));
    assert_eq!(admit(&mut sim, permit, 1, "/wt/kd-app-1"), Answer::refused(Refusal::NotFound), "spent");
    assert_eq!(admit(&mut sim, PermitId(77), 1, "/wt/kd-app-1"), Answer::refused(Refusal::NotFound), "forged");
}

/// The pane AddPane brings in, as its command names it.
fn pane_added(sim: &Sim) -> PaneId {
    sim.pending_matching(|cmd| matches!(cmd, Cmd::AddPane { .. }))
        .into_iter()
        .find_map(|due| match due.cmd {
            Cmd::AddPane { pane, .. } => Some(pane),
            _ => None,
        })
        .expect("a pane being added")
}

#[test]
fn the_first_member_of_a_checked_team_waits_for_the_save_even_if_facts_arrive_first() {
    let mut sim = Sim::starting(root_facts());
    sim.attach(test_project_id(), "else", "/else");
    let ask = sim.intent(Intent::CreateTeam {
        project: test_project_id(), team: team("n"), site: Site::Existing { cwd: Dir::new("/else") }, draft: draft(), members: vec![draft()],
    });
    let due = sim.pending_matching(|cmd| matches!(cmd, Cmd::AddTeam { .. })).pop().unwrap();
    let seat = Outcome::Seated { revision: Some(Revision(1)), panes: vec![PaneId(4)], remote: vec![] };
    let (read, _) = sim.team_facts(&test_project_id(), "root", &queries::ExistingTeamTarget::Main);
    let unrelated = sim.next_ask();
    sim.send(Event::BeginDetach { ask: unrelated, id: due.id, read: Box::new(read), usage: queries::FolderUsage::Free });
    assert_eq!(sim.refusal(unrelated), Some(Refusal::ProjectChanged));
    sim.send(Event::Answered { id: due.id, outcome: seat.clone() });
    assert!(!sim.state.ops[&due.id.op].sent[0].answered(), "a seat without permission");
    let begin = sim.begin_team(due.id);
    assert!(matches!(sim.answer(begin), Some(Answer::TeamTarget { .. })));
    sim.send(Event::Answered { id: due.id, outcome: seat });
    sim.revision = 1;
    sim.facts(|facts| { facts.panes.insert(PaneId(4), start_pane("n", "/else")); });
    assert_eq!(sim.answer(ask), None);
    assert!(sim.steps(4).is_empty());
    assert!(!sim.state.world.teams.contains_key(&team("n")));
    sim.save();
    sim.accepted_op(ask);
    assert_eq!(sim.state.world.panes[&PaneId(4)].start, Some(Dir::new("/else")));
    assert!(matches!(&sim.steps(4)[..], [due] if is_plan(&due.cmd)));
}

#[test]
fn a_linked_team_keeps_the_alias_for_rechecking_and_starts_at_the_registered_path() {
    use crate::domain::{doors::{CheckoutHead, LinkedIdentity, LinkedKey}, world::GitIdentity};

    let mut sim = Sim::starting(root_facts());
    sim.attach(test_project_id(), "offline", "/unavailable");
    let target = queries::ExistingTeamTarget::ProjectPath { path: Dir::new("/choice") };
    let (read, mut disk) = sim.team_facts(&test_project_id(), "root", &target);
    let inspection = disk.inspection.as_mut().unwrap();
    let uart = Dir::new("/wt/uart");
    let git = |root| GitIdentity { root, common: Dir::new("/repo/.git"), identity: None };
    inspection.selected.remove(1); // The unrelated repository cannot be read.
    let [main, alias] = inspection.selected.as_mut_slice() else { unreachable!() };
    main.git = Some(git(main.resolved.clone()));
    alias.resolved = uart.clone();
    alias.linked = true;
    alias.git = Some(git(uart.clone()));
    let checkout = Directory { device: alias.key.0, inode: alias.key.1, created: None };
    let admin = Directory { inode: 4, ..checkout };
    inspection.linked.push(uart.clone());
    inspection.linked_ids.insert(uart.clone(), LinkedIdentity { checkout, admin });
    inspection.checkout_heads.insert(uart.clone(), CheckoutHead { branch: Some("uart".into()), head: Some("abc".into()) });

    let preview = read.target_preview(&sim.state, None, target.clone(), &disk);
    let queries::TeamTargetPreview::Ready { checked, .. } = preview else { panic!("{preview:?}") };
    assert_eq!(checked.request.target, target);
    let project = &sim.state.world.projects[&test_project_id()];
    let mcp = read.mcp_team_request(&sim.state, &project.folders, Some("/choice")).unwrap();
    let queries::McpTeamSite::Ready { site: Site::Checked { checked: agent, .. }, .. } =
        read.mcp_team_site(&sim.state, mcp, &disk) else { panic!("expected a verified checkout") };
    assert_eq!(agent, checked);
    let destination = checked.destination();
    assert!(destination.source.is_some_and(|source| source.folder_id == "root" && source.registration.is_some()));
    assert_eq!(destination.cwd, uart);

    // The form names the registration it showed, and not only its path.
    disk.inspection.as_mut().unwrap().selected.last_mut().unwrap().path = uart.clone();
    let pick = |registration| {
        let target = queries::ExistingTeamTarget::Linked { path: uart.clone(), registration: Some(registration) };
        read.target_preview(&sim.state, None, target, &disk)
    };
    let key = checked.git.unwrap().registration.unwrap();
    let replaced = LinkedKey { admin: "1:5".into(), ..key.clone() };
    assert!(matches!(pick(key), queries::TeamTargetPreview::Ready { .. }));
    assert!(matches!(pick(replaced), queries::TeamTargetPreview::Refused { refusal: Refusal::FolderUnavailable { .. } }));

    let target = queries::ExistingTeamTarget::ProjectPath { path: uart.clone() };
    let mut missing = disk.clone();
    missing.inspection.as_mut().unwrap().linked_ids.clear();
    assert!(matches!(read.target_preview(&sim.state, None, target.clone(), &missing),
        queries::TeamTargetPreview::Refused { refusal: Refusal::FolderUnavailable { .. } }));

    let mut other = disk.inspection.as_ref().unwrap().selected[0].clone();
    other.path = Dir::new("/another");
    other.resolved = other.path.clone();
    other.key = (1, 8);
    other.git = Some(git(other.path.clone()));
    disk.inspection.as_mut().unwrap().selected.insert(0, other);
    sim.state.world.projects.get_mut(&test_project_id()).unwrap().folders.push(plain("another", "/another", None));
    assert!(matches!(read.target_preview(&sim.state, None, target, &disk),
        queries::TeamTargetPreview::Refused { refusal: Refusal::AmbiguousDirectory { .. } }));
}

#[test]
fn an_explicit_linked_source_survives_reordering_but_never_falls_back_to_another_folder() {
    use crate::domain::{doors::{CheckoutHead, LinkedIdentity}, world::GitIdentity};
    use queries::{ExistingTeamTarget, TeamTargetPreview};

    let mut sim = Sim::starting(root_facts());
    sim.attach(test_project_id(), "drivers", "/repo/drivers");
    let uart = Dir::new("/wt/uart");
    let path = ExistingTeamTarget::ProjectPath { path: uart.clone() };
    let (mut read, mut disk) = sim.team_facts(&test_project_id(), "root", &path);
    let git = |root| GitIdentity { root, common: Dir::new("/repo/.git"), identity: None };
    let inspection = disk.inspection.as_mut().unwrap();
    let [main, drivers, linked] = inspection.selected.as_mut_slice() else { unreachable!() };
    main.git = Some(git(main.path.clone()));
    drivers.git = main.git.clone();
    linked.linked = true;
    linked.git = Some(git(uart.clone()));
    let checkout = Directory { device: linked.key.0, inode: linked.key.1, created: None };
    let admin = Directory { inode: 4, ..checkout };
    let identity = LinkedIdentity { checkout, admin };
    let pick = ExistingTeamTarget::Linked { path: uart.clone(), registration: Some(identity.key()) };
    inspection.linked_ids.insert(uart.clone(), identity);
    inspection.checkout_heads.insert(uart.clone(), CheckoutHead { branch: Some("uart".into()), head: None });
    for _ in 0..2 {
        assert!(matches!(read.target_preview(&sim.state, None, path.clone(), &disk),
            TeamTargetPreview::Refused { refusal: Refusal::AmbiguousDirectory { .. } }));
        let preview = read.target_preview(&sim.state, None, pick.clone(), &disk);
        assert!(matches!(preview, TeamTargetPreview::Ready { checked, .. } if checked.source.folder_id == "root"));
        sim.state.world.projects.get_mut(&test_project_id()).unwrap().folders.reverse();
        disk.inspection.as_mut().unwrap().selected.swap(0, 1);
    }
    // A legacy project also has the linked directory itself attached.
    sim.attach(test_project_id(), "direct", uart.as_str());
    read.seq = sim.state.starts.facts.as_ref().unwrap().seq;
    let direct = read.target_preview(&sim.state, None, path, &disk);
    assert!(matches!(direct, TeamTargetPreview::Ready { checked, .. } if checked.source.folder_id == "direct"));
    let preview = read.target_preview(&sim.state, Some(team("1")), pick, &disk);
    let TeamTargetPreview::Ready { checked, users, .. } = preview else { panic!("{preview:?}") };
    assert_eq!(checked.source.folder_id, "root");
    let change = Intent::ChangeTeamTarget {
        project: test_project_id(), team: team("1"), site: Site::Checked { checked, users, share: false }, previous: None,
    };
    let mut missing = disk.clone();
    missing.inspection.as_mut().unwrap().selected.remove(0);
    let mut replaced = disk.clone();
    replaced.inspection.as_mut().unwrap().linked_ids.get_mut(&uart).unwrap().admin.inode += 1;
    let begin = |sim: &mut Sim, fresh| {
        let ask = sim.intent(change.clone());
        let due = sim.pending_matching(|cmd| matches!(cmd, Cmd::ChangeTeamTarget { .. })).pop().unwrap();
        let begin = sim.next_ask();
        sim.send(Event::BeginTeam { ask: begin, id: due.id, read: Box::new(read.clone()), disk: Box::new(fresh) });
        (ask, due, sim.answer(begin))
    };
    for fresh in [missing, replaced] {
        let (ask, _, grant) = begin(&mut sim, fresh);
        assert!(matches!(grant, Some(Answer::Refused { .. })));
        assert!(matches!(sim.refusal(ask), Some(Refusal::FolderUnavailable { .. })));
        assert_eq!(sim.state.world.team_cwd(&team("1")), Some(Dir::new("/wt/kd-app-1")));
    }
    let (ask, due, grant) = begin(&mut sim, disk);
    let Some(Answer::TeamTarget { destination, .. }) = grant else { panic!("missing grant") };
    assert_eq!(destination.source.unwrap().folder_id, "root");
    let outcome = sim.outcome_for(due.id, &due.cmd);
    sim.send(Event::Answered { id: due.id, outcome });
    sim.save();
    sim.accepted_op(ask);
    assert_eq!(sim.state.world.team_cwd(&team("1")), Some(uart));
}

#[test]
fn an_explicit_team_directory_never_defaults_or_chooses_between_aliases() {
    let mut sim = Sim::starting(root_facts());
    let target = queries::ExistingTeamTarget::ProjectPath { path: Dir::new("/alias") };
    let (read, mut disk) = sim.team_facts(&test_project_id(), "root", &target);
    let folders = &sim.state.world.projects[&test_project_id()].folders;
    for directory in [None, Some("root"), Some(" ")] {
        assert_eq!(read.mcp_team_request(&sim.state, folders, directory), Err(Refusal::DirectoryRequired));
    }
    let inspection = disk.inspection.as_mut().unwrap();
    let mut alias = inspection.selected.pop().unwrap();
    alias.resolved = Dir::new("/repo");
    inspection.known_keys.insert(alias.resolved.clone(), alias.key);
    inspection.selected = vec![alias.clone()];
    let preview = read.target_preview(&sim.state, Some(team("1")), target.clone(), &disk);
    let queries::TeamTargetPreview::Ready { checked, .. } = preview else { panic!("alias") };
    assert_eq!(checked.cwd, Dir::new("/repo"));
    sim.attach(test_project_id(), "second", "/second");
    let read = queries::FolderUsageRead { seq: sim.state.starts.facts.as_ref().unwrap().seq, ..read };
    let folders = &sim.state.world.projects[&test_project_id()].folders;
    let request = read.mcp_team_request(&sim.state, folders, Some("/alias")).unwrap();
    disk.inspection.as_mut().unwrap().known_keys.insert(Dir::new("/second"), alias.key);
    assert!(matches!(read.mcp_team_site(&sim.state, request, &disk),
        queries::McpTeamSite::Refused { refusal: Refusal::AmbiguousDirectory { .. } }));
    disk.inspection.as_mut().unwrap().known_keys.clear();
    assert!(matches!(read.target_preview(&sim.state, None, target, &disk),
        queries::TeamTargetPreview::Refused { refusal: Refusal::FolderUnavailable { .. } }));
}

#[test]
fn a_missing_worktree_start_only_releases_independent_team_targets() {
    use queries::{ExistingTeamTarget, TeamTargetPreview};

    let mut sim = Sim::starting(root_facts());
    let mut gone = owned(2);
    let destination = queries::MissingDirectory { path: gone.ticket.path.clone(), device: 1 };
    let canonical = destination.path.clone();
    gone.ticket.path = Dir::new("/alias/kd-app-2");
    let start = gone.ticket.path.clone();
    let (mut read, mut disk) = sim.team_facts(&elsewhere(), "root", &ExistingTeamTarget::Main);
    read.history.records.insert(test_project_id(), vec![migration::RecordedStart {
        agent: "cli".into(), session_id: "s".into(), cwd: start.as_str().into(),
        branch: Some(gone.ticket.branch.clone()), team_id: Some(gone.team.clone()), bound_at: None,
    }]);
    disk.missing.insert(start.clone(), destination);
    assert!(matches!(read.target_preview(&sim.state, None, ExistingTeamTarget::Main, &disk),
        TeamTargetPreview::Ready { requires_share: false, .. }));
    sim.state.receipts.push(gone);
    let preview = |disk: &queries::FolderUsageDisk| {
        read.target_preview(&sim.state, None, ExistingTeamTarget::Main, disk)
    };
    assert!(matches!(preview(&disk), TeamTargetPreview::Ready { requires_share: false, .. }));
    let mut moved = disk.clone();
    moved.inspection.as_mut().unwrap().selected[0].key = (1, 3);
    assert!(matches!(preview(&moved), TeamTargetPreview::UsageUnknown { .. }),
        "the old checkout is now the selected directory");

    let mut different_parent = disk.clone();
    different_parent.missing.get_mut(&start).unwrap().path = Dir::new("/other/kd-app-2");
    assert!(matches!(preview(&different_parent), TeamTargetPreview::UsageUnknown { .. }));

    let mut canonical_read = read.clone();
    canonical_read.history.records.get_mut(&test_project_id()).unwrap()[0].cwd = canonical.as_str().into();
    let mut canonical_disk = disk.clone();
    canonical_disk.missing.insert(canonical.clone(), queries::MissingDirectory { path: canonical.clone(), device: 1 });
    let canonical_preview = |disk: &queries::FolderUsageDisk| {
        canonical_read.target_preview(&sim.state, None, ExistingTeamTarget::Main, disk)
    };
    assert!(matches!(canonical_preview(&canonical_disk), TeamTargetPreview::Ready { requires_share: false, .. }));
    canonical_disk.missing.get_mut(&canonical).unwrap().device = 2;
    assert!(matches!(canonical_preview(&canonical_disk), TeamTargetPreview::UsageUnknown { .. }),
        "the canonical checkout name is on a different volume");

    // Neither name is independent, even when only a case-sensitive disk distinguishes the target.
    for path in ["/wt", "/ALIAS/kd-app-2/src"] {
        let mut state = sim.state.clone();
        state.world.projects.get_mut(&elsewhere()).unwrap().folders.push(plain("over", path, None));
        let read = queries::FolderUsageRead { folder_id: "over".into(), ..read.clone() };
        let mut overlap = disk.clone();
        let selected = &mut overlap.inspection.as_mut().unwrap().selected[0];
        (selected.path, selected.resolved) = (Dir::new(path), Dir::new(path));
        assert!(matches!(
            read.target_preview(&state, None, ExistingTeamTarget::Main, &overlap),
            TeamTargetPreview::UsageUnknown { .. }
        ));
    }
    disk.missing.get_mut(&start).unwrap().device = 2;
    assert!(matches!(preview(&disk), TeamTargetPreview::UsageUnknown { .. }));
    disk.missing.get_mut(&start).unwrap().device = 1;
    disk.journal_confirmed = false;
    assert!(matches!(preview(&disk), TeamTargetPreview::UsageUnknown { .. }));
    disk.journal_confirmed = true;
    disk.missing.clear();
    assert!(matches!(preview(&disk), TeamTargetPreview::UsageUnknown { .. }));
    disk.resolved.insert(start, Dir::new("/b"));
    assert!(matches!(preview(&disk), TeamTargetPreview::Ready { requires_share: true, .. }));
}

#[test]
fn the_first_folder_is_only_attached_with_the_saved_team_even_if_its_reply_is_late() {
    use crate::domain::{doors::CheckoutHead, world::GitIdentity};
    use queries::{ExistingTeamTarget, TeamTargetPreview};

    let mut sim = Sim::starting(root_facts());
    let (mut read, mut disk) = sim.team_facts(&elsewhere(), "root", &ExistingTeamTarget::Main);
    sim.state.world.projects.get_mut(&elsewhere()).unwrap().folders.clear();
    sim.facts(|facts| facts.projects.get_mut(&elsewhere()).unwrap().folders.clear());
    read.seq = sim.state.starts.facts.as_ref().unwrap().seq;
    read.folder_id.clear();
    assert!(matches!(read.mcp_team_request(&sim.state, &[], Some("/b")), Err(Refusal::FolderUnavailable { .. })));
    let target = ExistingTeamTarget::Attach { path: "/b".into() };
    let check = read.target_request(None, target.clone()).inspection(&sim.state).unwrap();
    let inspection = disk.inspection.as_mut().unwrap();
    inspection.bases = check.bases;
    let root = Dir::new("/b");
    inspection.selected[0].git = Some(GitIdentity {
        root: root.clone(), common: Dir::new("/b/.git"), identity: None,
    });
    inspection.checkout_heads.insert(root, CheckoutHead { branch: Some("main".into()), head: None });
    let missing = Dir::new("/wt/kd-app-1");
    disk.resolved.remove(&missing).unwrap();
    disk.missing.insert(missing.clone(), queries::MissingDirectory { path: missing, device: 1 });
    let preview = read.target_preview(&sim.state, None, target, &disk);
    let TeamTargetPreview::Ready { checked, users, requires_share: false } = preview else { panic!("{preview:?}") };
    let folder = checked.attach.clone().unwrap();
    assert_eq!(checked.source.folder_id, folder.id);
    // Cancelling here sends no intent. No other write is pending.
    let empty = |sim: &Sim| sim.state.world.projects[&elsewhere()].folders.is_empty()
        && !sim.state.world.teams.contains_key(&team("first"));
    assert!(empty(&sim) && sim.pending().is_empty());
    read.folder_id.clone_from(&folder.id);
    disk.inspection.as_mut().unwrap().selected[0].id = "new-inspection".into();
    let create = Intent::CreateTeam {
        project: elsewhere(), team: team("first"), draft: draft(), members: vec![],
        site: Site::Checked { checked, users, share: false },
    };
    for rejected in [true, false] {
        let ask = sim.intent(create.clone());
        let due = sim.pending_matching(|cmd| matches!(cmd, Cmd::AddTeam { .. })).pop().unwrap();
        let begin = sim.next_ask();
        sim.send(Event::BeginTeam { ask: begin, id: due.id, read: Box::new(read.clone()), disk: Box::new(disk.clone()) });
        let Some(Answer::TeamTarget { destination, .. }) = sim.answer(begin) else { panic!("missing grant") };
        assert_eq!(destination.source.unwrap().folder_id, folder.id);
        if rejected {
            sim.send(Event::Answered { id: due.id, outcome: Outcome::Rejected { why: why("failed") } });
            assert!(sim.refusal(ask).is_some() && empty(&sim));
            continue;
        }
        let outcome = sim.outcome_for(due.id, &due.cmd);
        sim.save();
        assert!(empty(&sim) && sim.answer(ask).is_none());
        sim.send(Event::Answered { id: due.id, outcome: outcome.clone() });
        sim.send(Event::Answered { id: due.id, outcome });
        sim.accepted_op(ask);
        let mut attached = *folder.clone();
        attached.common = attached.git_identity.as_ref().map(|git| git.common.clone());
        assert_eq!(sim.state.world.projects[&elsewhere()].folders, vec![attached]);
        assert_eq!(sim.state.world.team_cwd(&team("first")), Some(Dir::new("/b")));
    }
}

#[test]
fn moving_to_a_sibling_folder_rechecks_a_missing_start_shared_by_a_team_pane_and_session() {
    use queries::{ExistingTeamTarget, FolderUser, TeamTargetPreview};

    let mut facts = root_facts();
    facts.projects.get_mut(&test_project_id()).unwrap().teams.insert(team("r"), start::StartDirectory {
        cwd: "/repo".into(), assigned_at: Revision(0), source: None,
    });
    let missing = Dir::new("/wt/kd-app-1");
    let mut deck = start_deck();
    for pane in &mut deck.projects[0].panes {
        if pane.team == team("1") {
            pane.start = Some(missing.clone());
        }
    }
    let mut sim = Sim::starting_with(deck, facts);
    sim.attach(test_project_id(), "sibling", "/sibling");
    let target = ExistingTeamTarget::Main;
    let (mut read, mut disk) = sim.team_facts(&test_project_id(), "sibling", &target);
    // A migrated team without a receipt, with a pane and a retained start.
    sim.state.receipts.clear();
    disk.resolved.remove(&missing).unwrap();
    disk.missing.insert(missing.clone(), queries::MissingDirectory { path: missing.clone(), device: 1 });
    read.history.records.insert(test_project_id(), vec![migration::RecordedStart {
        agent: "cli-a".into(), session_id: "old".into(), cwd: missing.as_str().into(),
        branch: Some("kd/app/1".into()), team_id: Some(team("1")), bound_at: None,
    }]);
    let preview = |sim: &Sim, read: &queries::FolderUsageRead, disk: &queries::FolderUsageDisk| {
        read.target_preview(&sim.state, Some(team("r")), target.clone(), disk)
    };
    let offered = preview(&sim, &read, &disk);
    let TeamTargetPreview::Ready { checked, users, requires_share: false } = offered else { panic!("{offered:?}") };
    assert_eq!(checked.source.folder_id, "sibling");
    let change = |checked, users, share| Intent::ChangeTeamTarget {
        project: test_project_id(), team: team("r"), site: Site::Checked { checked, users, share }, previous: None,
    };
    let begin = |sim: &mut Sim, site, disk: &queries::FolderUsageDisk| {
        let ask = sim.intent(site);
        let due = sim.pending_matching(|cmd| matches!(cmd, Cmd::ChangeTeamTarget { .. })).pop()
            .unwrap_or_else(|| panic!("change refused before recheck: {:?}", sim.answer(ask)));
        let begin = sim.next_ask();
        sim.send(Event::BeginTeam { ask: begin, id: due.id, read: Box::new(read.clone()), disk: Box::new(disk.clone()) });
        (ask, begin, due)
    };

    // The old name can reappear as an alias into the chosen directory.
    let mut restored = disk.clone();
    restored.missing.clear();
    restored.resolved.insert(missing.clone(), Dir::new("/sibling"));
    let (ask, refused, _) = begin(&mut sim, change(checked, users, false), &restored);
    assert_eq!(sim.refusal(refused), Some(Refusal::LocationHeld));
    assert_eq!(sim.refusal(ask), Some(Refusal::LocationHeld));
    let offered = preview(&sim, &read, &restored);
    let TeamTargetPreview::Ready { checked, users, requires_share: true } = offered else { panic!("{offered:?}") };
    assert!(users.iter().any(|entry| matches!(entry.user, FolderUser::Team { .. })));
    assert!(users.iter().any(|entry| matches!(entry.user, FolderUser::Pane { .. })));
    assert!(users.iter().any(|entry| matches!(entry.user, FolderUser::Session { .. })));
    let unshared = sim.intent(change(checked.clone(), users.clone(), false));
    assert_eq!(sim.refusal(unshared), Some(Refusal::LocationHeld));
    let (ask, granted, due) = begin(&mut sim, change(checked, users, true), &restored);
    assert!(matches!(sim.answer(granted), Some(Answer::TeamTarget { .. })));
    let outcome = sim.outcome_for(due.id, &due.cmd);
    sim.send(Event::Answered { id: due.id, outcome });
    sim.save();
    sim.accepted_op(ask);
    assert_eq!(sim.state.world.team_cwd(&team("r")), Some(Dir::new("/sibling")));
    assert_eq!(sim.state.world.team_cwd(&team("1")), Some(missing));
}

#[test]
fn a_new_user_between_preview_and_begin_invalidates_even_explicit_share() {
    let mut sim = Sim::starting(root_facts());
    let create = |site| Intent::CreateTeam { project: test_project_id(), team: team("n"), site, draft: draft(), members: vec![] };
    let old = sim.intent(create(in_root()));
    sim.apply(|cmd| matches!(cmd, Cmd::AddTeam { .. }));
    assert_eq!(sim.refusal(old), Some(Refusal::LocationHeld));
    let shown = sim.checked_main("root", true);
    let unknown = sim.intent(create(shown.clone()));
    let due = sim.pending_matching(|cmd| matches!(cmd, Cmd::AddTeam { .. })).pop().unwrap();
    let (read, mut disk) = sim.team_facts(&test_project_id(), "root", &queries::ExistingTeamTarget::Main);
    disk.journal_confirmed = false;
    let begin = sim.next_ask();
    sim.send(Event::BeginTeam { ask: begin, id: due.id, read: Box::new(read), disk: Box::new(disk) });
    assert_eq!(sim.refusal(begin), Some(Refusal::LocationHeld));
    assert_eq!(sim.refusal(unknown), Some(Refusal::LocationHeld));

    let ask = sim.intent(create(shown));
    sim.intent(seat("r"));
    sim.apply(|cmd| matches!(cmd, Cmd::AddPane { .. }));
    sim.save();
    sim.apply(|cmd| matches!(cmd, Cmd::AddTeam { .. }));
    assert_eq!(sim.refusal(ask), Some(Refusal::LocationHeld));
    assert!(!sim.state.world.teams.contains_key(&team("n")));
    assert!(!sim.carried.iter().any(|cmd| matches!(cmd, Cmd::AddTeam { .. })));
}

fn change_to_other_project_root(sim: &mut Sim) -> Intent {
    let mut folder = sim.state.world.projects[&elsewhere()].folders[0].clone();
    folder.id = "other".into();
    sim.state.world.projects.get_mut(&test_project_id()).unwrap().folders.push(folder);
    let target = queries::ExistingTeamTarget::Main;
    let (read, disk) = sim.team_facts(&test_project_id(), "other", &target);
    let preview = read.target_preview(&sim.state, Some(team("1")), target, &disk);
    let queries::TeamTargetPreview::Ready { checked, users, .. } = preview else { panic!("{preview:?}") };
    Intent::ChangeTeamTarget { project: test_project_id(), team: team("1"), site: Site::Checked { checked, users, share: false }, previous: None }
}

#[test]
fn confirming_a_migrated_team_at_its_cwd_only_fills_a_missing_source() {
    use crate::domain::{doors::{CheckoutHead, LinkedIdentity}, world::GitIdentity};
    use queries::{ExistingTeamTarget, TeamTargetPreview};

    let mut sim = Sim::starting(root_facts());
    let cwd = Dir::new("/wt/kd-app-1");
    let target = ExistingTeamTarget::ProjectPath { path: cwd.clone() };
    let (mut read, mut disk) = sim.team_facts(&test_project_id(), "root", &target);
    let inspection = disk.inspection.as_mut().unwrap();
    let [main, linked] = inspection.selected.as_mut_slice() else { unreachable!() };
    let git = |root| GitIdentity { root, common: Dir::new("/repo/.git"), identity: None };
    main.git = Some(git(main.path.clone()));
    linked.git = Some(git(cwd.clone()));
    linked.linked = true;
    linked.key = (1, 3);
    let checkout = Directory { device: 1, inode: 3, created: None };
    let admin = Directory { inode: 5, ..checkout };
    inspection.linked_ids.insert(cwd.clone(), LinkedIdentity { checkout, admin });
    inspection.checkout_heads.insert(cwd.clone(), CheckoutHead { branch: Some("kd/app/1".into()), head: None });
    let change = |sim: &Sim, read: &queries::FolderUsageRead| {
        let preview = read.target_preview(&sim.state, Some(team("1")), target.clone(), &disk);
        let TeamTargetPreview::Ready { checked, users, .. } = preview else { panic!("{preview:?}") };
        Intent::ChangeTeamTarget {
            project: test_project_id(), team: team("1"), site: Site::Checked { checked, users, share: false }, previous: None,
        }
    };
    let panes = sim.state.world.panes.clone();
    let refuse = |sim: &mut Sim, read: &queries::FolderUsageRead| {
        let intent = change(sim, read);
        let ask = sim.intent(intent);
        assert_eq!(sim.refusal(ask), Some(Refusal::Changed));
        assert!(sim.pending_matching(|cmd| matches!(cmd, Cmd::ChangeTeamTarget { .. })).is_empty());
    };
    // Only the old receipt still knows registration 1:4 at this path.
    refuse(&mut sim, &read);
    sim.state.receipts.clear();
    let intent = change(&sim, &read);
    let ask = sim.intent(intent);
    let due = sim.pending_matching(|cmd| matches!(cmd, Cmd::ChangeTeamTarget { .. })).pop().unwrap();
    let begin = sim.next_ask();
    sim.send(Event::BeginTeam { ask: begin, id: due.id, read: Box::new(read.clone()), disk: Box::new(disk.clone()) });
    let Some(Answer::TeamTarget { destination, .. }) = sim.answer(begin) else { panic!("missing grant") };
    assert_eq!(destination.cwd, cwd);
    let mut source = destination.source.unwrap();
    assert_eq!(source.registration.as_ref().unwrap().admin, "1:5");
    let outcome = sim.outcome_for(due.id, &due.cmd);
    sim.send(Event::Answered { id: due.id, outcome });
    assert!(sim.answer(ask).is_none());
    sim.facts(|facts| {
        let at = facts.projects.get_mut(&test_project_id()).unwrap().teams.get_mut(&team("1")).unwrap();
        at.source = Some(source.clone());
        at.assigned_at = facts.deck_rev;
    });
    sim.save();
    sim.accepted_op(ask);
    assert_eq!(sim.state.world.panes, panes);
    assert_eq!(sim.state.world.team_cwd(&team("1")), Some(cwd));
    assert!(sim.state.receipts.is_empty());

    read.seq = sim.state.starts.facts.as_ref().unwrap().seq;
    refuse(&mut sim, &read); // Already confirmed.
    source.registration = Some(registered());
    sim.facts(|facts| facts.projects.get_mut(&test_project_id()).unwrap().teams.get_mut(&team("1")).unwrap().source = Some(source));
    read.seq = sim.state.starts.facts.as_ref().unwrap().seq;
    refuse(&mut sim, &read); // A saved source alone also rules out replacement.
}

#[test]
fn a_target_change_and_a_creation_in_another_project_hold_the_same_directory_until_saved() {
    for change_first in [true, false] {
        let mut sim = Sim::starting(root_facts());
        let change = change_to_other_project_root(&mut sim);
        let create = Intent::CreateTeam { project: elsewhere(), team: team("n"), site: Site::Existing { cwd: Dir::new("/b") }, draft: draft(), members: vec![] };
        let (first, second) = if change_first { (change, create) } else { (create, change) };
        let accepted = sim.intent(first);
        let refused = sim.intent(second);
        sim.apply(|cmd| match cmd {
            Cmd::ChangeTeamTarget { .. } => change_first,
            Cmd::AddTeam { .. } => !change_first,
            _ => false,
        });
        sim.apply(|cmd| matches!(cmd, Cmd::ChangeTeamTarget { .. } | Cmd::AddTeam { .. }));
        assert_eq!(sim.refusal(refused), Some(Refusal::LocationHeld));
        assert_eq!(sim.answer(accepted), None);
        assert_eq!(sim.state.world.team_cwd(&team("1")), Some(Dir::new("/wt/kd-app-1")));
        if change_first {
            let early = sim.intent(seat("1"));
            assert_eq!(sim.refusal(early), Some(Refusal::Busy));
        }
        sim.save();
        sim.accepted_op(accepted);
        let expected = if change_first { "/b" } else { "/wt/kd-app-1" };
        assert_eq!(sim.state.world.team_cwd(&team("1")), Some(Dir::new(expected)));
    }
}

#[test]
fn a_target_change_excludes_git_writes_in_that_checkout_until_rejection_or_save() {
    let write = |sim: &mut Sim, project: ProjectId| {
        let generation = sim.state.live_roots().0[&project].folders["root"].generation;
        let ask = sim.next_ask();
        sim.send(Event::BeginRootWrite { ask, project, team: None, folder_id: Some("root".into()), generation, registration: None, claim: Default::default() });
        sim.answer(ask).unwrap()
    };
    let mut sim = Sim::starting(root_facts());
    let change = change_to_other_project_root(&mut sim);
    let Answer::Leased { permit } = write(&mut sim, elsewhere()) else { panic!("free checkout") };
    let blocked = sim.intent(change.clone());
    sim.apply(|cmd| matches!(cmd, Cmd::ChangeTeamTarget { .. }));
    assert_eq!(sim.refusal(blocked), Some(Refusal::LocationHeld));
    sim.send(Event::WriteEnded { permit });

    sim.intent(change.clone());
    let due = sim.pending_matching(|cmd| matches!(cmd, Cmd::ChangeTeamTarget { .. })).pop().unwrap();
    let begin = sim.begin_team(due.id);
    assert!(matches!(sim.answer(begin), Some(Answer::TeamTarget { .. })));
    assert!(queries::claims(&sim.state, &Dir::new("/b")).contains(&queries::Claim::Creation { op: due.id.op }));
    assert_eq!(write(&mut sim, elsewhere()), Answer::refused(Refusal::Busy));
    assert!(matches!(write(&mut sim, test_project_id()), Answer::Leased { .. }));
    sim.send(Event::Answered { id: due.id, outcome: Outcome::Rejected { why: why("failed") } });
    let Answer::Leased { permit } = write(&mut sim, elsewhere()) else { panic!("released on rejection") };
    sim.send(Event::WriteEnded { permit });
    let accepted = sim.intent(change);
    sim.apply(|cmd| matches!(cmd, Cmd::ChangeTeamTarget { .. }));
    assert_eq!(write(&mut sim, elsewhere()), Answer::refused(Refusal::Busy));
    sim.save();
    sim.accepted_op(accepted);
    assert!(matches!(write(&mut sim, elsewhere()), Answer::Leased { .. }));
}

/// A team whose checkout is still being made keeps every launch out: there
/// is no folder to start in yet. Once git made it, its creation waits only
/// for its save, and the pane launches.
#[test]
fn a_pane_on_a_team_whose_checkout_is_being_made_launches_only_once_git_made_it() {
    let mut sim = Sim::booted();
    sim.intent(Intent::CreateTeam { project: test_project_id(), team: team("n"), site: Site::New { place: None, base: None, source: from_root() }, draft: draft(), members: vec![] });
    applied_unsaved(&mut sim);
    let TeamAt::Creating { op, ticket } = sim.state.world.teams[&team("n")].at.clone() else { panic!("its checkout is being made") };
    sim.intent(seat("n"));
    let landed = pane_added(&sim);
    sim.apply(|cmd| matches!(cmd, Cmd::AddPane { .. }));
    assert_eq!(lease(&mut sim, landed.0, ticket.path.as_str()), Answer::refused(Refusal::Busy));
    let attempt = sim.intent(Intent::CreateTeam {
        project: test_project_id(), team: team("else"), members: vec![], draft: draft(),
        site: Site::Existing { cwd: Dir::new(&format!("{}/nested", ticket.path.as_str())) },
    });
    assert_eq!(sim.refusal(attempt), Some(Refusal::LocationHeld));

    sim.send(Event::Created { op, result: Ok(birth()) });
    assert!(sim.state.ops.contains_key(&op), "the creation still waits for its save");
    let Answer::Leased { permit } = lease(&mut sim, landed.0, ticket.path.as_str()) else { panic!("leased once git made it") };
    assert!(matches!(admit(&mut sim, permit, landed.0, ticket.path.as_str()), Answer::Admitted { .. }));
}

/// A pane the machine has no row for yet — the page asks for it the moment
/// it applies its addition, before it reports it — is judged by the team
/// the operation bringing it in lands it on, so its lease reads what its
/// admission will once the row is there.
#[test]
fn a_pane_with_no_row_yet_is_judged_by_the_team_its_operation_brings_it_in_on() {
    let unseen = |sim: &Sim, pane: PaneId| assert!(!sim.state.world.panes.contains_key(&pane), "no row yet");

    // A seat onto a team whose disband waits for it: the team is leaving.
    let mut sim = Sim::booted();
    sim.intent(seat("1"));
    let landed = pane_added(&sim);
    sim.close(disband("1", Consent::default()));
    unseen(&sim, landed);
    assert_eq!(lease(&mut sim, landed.0, "/elsewhere"), Answer::refused(Refusal::TargetLeaving), "a seat on a leaving team");

    // A fork onto a team, its pane asked of the deck — the page's way for
    // every fork: the plan is there before the row.
    let forked_into = |name: &str| {
        let mut sim = Sim::booted();
        sim.intent(fork_into(name));
        sim.write_journals();
        let op = *sim.state.ops.keys().next().expect("the fork");
        sim.apply(|cmd| matches!(cmd, Cmd::Fork { .. }));
        sim.send(Event::HookEnded { op });
        sim.flush_journals();
        let pane = pane_added(&sim);
        (sim, pane)
    };
    let (mut sim, pane) = forked_into("r");
    unseen(&sim, pane);
    assert!(matches!(lease(&mut sim, pane.0, "/elsewhere"), Answer::Leased { .. }), "a fork onto a team that stands");
    let (mut sim, pane) = forked_into("1");
    sim.close(disband("1", Consent::default()));
    unseen(&sim, pane);
    assert_eq!(lease(&mut sim, pane.0, "/elsewhere"), Answer::refused(Refusal::TargetLeaving), "a fork onto a leaving team");

    // A creation's member, its team asked of the deck and not added yet.
    let member_of = |site: Site| {
        let mut sim = Sim::starting(root_facts());
        sim.intent(Intent::CreateTeam { project: test_project_id(), team: team("n"), site, draft: draft(), members: vec![draft()] });
        for _ in 0..3 {
            sim.write_journals();
            for effect in sim.owed() {
                if let Effect::Probe { op, path, .. } = effect {
                    sim.send(planned(op, path, false));
                }
            }
            sim.apply(|cmd| !matches!(cmd, Cmd::AddTeam { .. }));
        }
        let member = sim
            .pending_matching(|cmd| matches!(cmd, Cmd::AddTeam { .. }))
            .into_iter()
            .find_map(|due| match due.cmd {
                Cmd::AddTeam { members, .. } => Some(members[0].pane),
                _ => None,
            })
            .expect("the team asked of the deck");
        unseen(&sim, member);
        (sim, member)
    };
    let (mut sim, member) = member_of(Site::New { place: None, base: None, source: from_root() });
    assert_eq!(lease(&mut sim, member.0, "/elsewhere"), Answer::refused(Refusal::Busy), "a checkout still to make");
    let (mut sim, member) = member_of(in_root());
    let reason = |sim: &Sim| launch::lease_refusal(&snapshot::Reading::live(&sim.state), &test_project_id(), Some(&LaunchOwner::Pane { pane: member }), None);
    assert_eq!(reason(&sim), Some(Refusal::Busy), "the unsaved team");
    sim.close(Intent::CloseProject { project: test_project_id(), consent: Consent::default() });
    assert_eq!(reason(&sim), Some(Refusal::TargetLeaving), "a creation a Close took over");

    // A pane nothing brings in, and one forgotten.
    let mut sim = Sim::booted();
    assert_eq!(lease(&mut sim, 99, "/elsewhere"), Answer::refused(Refusal::NotFound), "not known");
    sim.close(close_agent(2));
    sim.drive();
    unseen(&sim, PaneId(2));
    assert_eq!(lease(&mut sim, 2, "/elsewhere"), Answer::refused(Refusal::TargetLeaving), "forgotten");
}

/// Every command an owner is due answered, every place free — but no
/// worktree made and nothing saved: what the deck shows before git and the
/// save catch up.
fn applied_unsaved(sim: &mut Sim) {
    for _ in 0..3 {
        sim.write_journals();
        for effect in sim.owed() {
            if let Effect::Probe { op, path, .. } = effect {
                sim.send(planned(op, path, false));
            }
        }
        sim.apply(|_| true);
    }
}

/// What a pane is shown and what its launch is told are one reading: the
/// launch is refused exactly when the snapshot shows the pane's project,
/// its team or the pane itself anything but live. A suspended pane is at
/// rest: no operation has it, and whether it rises is not the door's to say.
/// A team gets to tearing down or owed only once its Close is accepted, and
/// that forgets it: every pane on it shows leaving already, so the team's
/// own reading never decides there, and no case here could tell it apart.
#[test]
fn a_launch_is_refused_exactly_when_the_snapshot_shows_its_pane_its_team_or_its_project_not_live() {
    let root = |sim: &Sim, members| Intent::CreateTeam { project: test_project_id(), team: team("n"), site: sim.checked_main("root", true), draft: draft(), members };
    let worktree = || Intent::CreateTeam { project: test_project_id(), team: team("n"), site: Site::New { place: None, base: None, source: from_root() }, draft: draft(), members: vec![draft()] };
    let fork_into_new_worktree = Intent::Continue {
        project: test_project_id(),
        landing: Landing::NewTeam { team: team("n"), site: Site::New { place: None, base: None, source: from_root() }, draft: draft() },
        source: SessionKey { agent: "claude".into(), session: "s1".into() },
        how: Continuation::Fork,
        member: draft(),
    };
    let other = ProjectId("ws-b".into());
    let new_project = Intent::CreateProject { project: other.clone(), name: "b".into(), worktree_base: None, folders: vec!["/b".into()] };
    let first_team = Intent::CreateTeam { project: other.clone(), team: team("b"), site: Site::Existing { cwd: Dir::new("/b") }, draft: draft(), members: vec![draft()] };

    use PanePhase as P;
    use TeamPhase as T;
    use ProjectPhase as W;
    // Each case: what it is, what the snapshot shows of the pane's
    // project, team and pane — so a case cannot drift off the reading it
    // names — and how to get there from the booted deck, returning the pane.
    type Arrange = Box<dyn Fn(&mut Sim) -> PaneId>;
    let cases: Vec<(&str, (W, T, P), Arrange)> = vec![
        ("a live pane", (W::Live, T::Live, P::Live), Box::new(|_| PaneId(1))),
        ("a pane whose team is being disbanded", (W::Live, T::Leaving, P::Leaving), Box::new(|sim| {
            sim.close(disband("1", Consent::default()));
            PaneId(1)
        })),
        // The team's reading alone: the pane landed by a seat the disband
        // waits for is neither captured nor forgotten yet.
        ("a live pane seated on a team whose disband waits for the seat", (W::Live, T::Leaving, P::Live), Box::new(|sim| {
            sim.intent(seat("1"));
            let landed = pane_added(sim);
            sim.close(disband("1", Consent::default()));
            sim.apply(|cmd| matches!(cmd, Cmd::AddPane { .. }));
            landed
        })),
        ("a pane being restarted", (W::Live, T::Live, P::Restarting), Box::new(|sim| {
            *sim = fresh_and_running().0;
            sim.intent(sim.restart_request(PaneId(1), RestartMode::Fresh));
            PaneId(1)
        })),
        ("a pane being suspended", (W::Live, T::Live, P::Suspending), Box::new(|sim| {
            sim.intent(Intent::Suspend { project: test_project_id(), pane: PaneId(1) });
            PaneId(1)
        })),
        ("a suspended pane", (W::Live, T::Live, P::Suspended), Box::new(|sim| {
            sim.intent(Intent::Suspend { project: test_project_id(), pane: PaneId(1) });
            sim.drive();
            PaneId(1)
        })),
        ("a forgotten pane no teardown has: a fork being taken back", (W::Live, T::Live, P::Leaving), Box::new(|sim| {
            let ask = sim.intent(fork_into("r"));
            sim.write_journals();
            let op = *sim.state.ops.keys().next().expect("the fork");
            sim.apply(|cmd| matches!(cmd, Cmd::Fork { .. }));
            sim.send(Event::HookEnded { op });
            sim.flush_journals();
            sim.apply(|cmd| matches!(cmd, Cmd::AddPane { .. }));
            sim.save();
            let Some(Answer::Accepted { minted, .. }) = sim.answer(ask) else { panic!("the fork landed") };
            let pane = minted.panes[0];
            let session = sim.appear(LaunchOwner::Pane { pane }, None, Some("/repo"));
            sim.send(Event::SessionEnded { session });
            assert!(sim.state.forgotten.panes.contains(&pane) && sim.state.world.panes.contains_key(&pane), "forgotten, its row not gone yet");
            pane
        })),
        ("a pane in a project being closed", (W::Closing, T::Leaving, P::Leaving), Box::new(|sim| {
            sim.close(Intent::CloseProject { project: test_project_id(), consent: Consent::default() });
            PaneId(3)
        })),
        ("a pane in a project being archived", (W::Archiving, T::Live, P::Live), Box::new(|sim| {
            sim.intent(Intent::Archive { project: test_project_id() });
            PaneId(3)
        })),
        ("a pane in an archived project", (W::Archived, T::Live, P::Suspended), Box::new(|sim| {
            sim.intent(Intent::Archive { project: test_project_id() });
            sim.drive();
            PaneId(3)
        })),
        ("a pane in a project being restored", (W::Restoring, T::Live, P::Suspended), Box::new(|sim| {
            sim.intent(Intent::Archive { project: test_project_id() });
            sim.drive();
            sim.intent(Intent::Restore { project: test_project_id() });
            PaneId(3)
        })),
        ("the member of a team whose checkout git failed to make", (W::Live, T::Failed, P::Live), Box::new(move |sim| {
            sim.intent(Intent::CreateTeam { project: test_project_id(), team: team("n"), site: Site::New { place: None, base: None, source: from_root() }, draft: draft(), members: vec![draft()] });
            applied_unsaved(sim);
            let TeamAt::Creating { op, .. } = sim.state.world.teams[&team("n")].at else { panic!("its checkout is being made") };
            sim.send(Event::Created { op, result: Err(CreateError::Refused("refused".into())) });
            sim.state.world.members(&team("n"))[0]
        })),
        ("the member of a saved team made at the root", (W::Live, T::Live, P::Live), Box::new(move |sim| {
            *sim = Sim::starting(root_facts());
            sim.intent(root(sim, vec![draft()]));
            sim.drive();
            sim.state.world.members(&team("n"))[0]
        })),
        ("a pane seated on a saved team at the root", (W::Live, T::Live, P::Live), Box::new(move |sim| {
            *sim = Sim::starting(root_facts());
            sim.intent(root(sim, Vec::new()));
            sim.drive();
            sim.intent(seat("n"));
            sim.apply(|cmd| matches!(cmd, Cmd::AddPane { .. }));
            sim.state.world.members(&team("n"))[0]
        })),
        ("the member of a team whose checkout git is still making", (W::Live, T::Creating, P::Live), Box::new(move |sim| {
            sim.intent(worktree());
            applied_unsaved(sim);
            sim.state.world.members(&team("n"))[0]
        })),
        ("the pane of a fork onto a team whose checkout git is still making", (W::Live, T::Creating, P::Live), Box::new(move |sim| {
            sim.intent(fork_into_new_worktree.clone());
            applied_unsaved(sim);
            sim.state.world.members(&team("n"))[0]
        })),
        ("the member of the first team of a newly saved project", (W::Live, T::Live, P::Live), Box::new(move |sim| {
            let mut start = root_facts();
            start.projects.remove(&elsewhere());
            let mut initial = start_deck();
            initial.projects.pop();
            *sim = Sim::new(Vec::new());
            let handshake = sim.next_ask();
            sim.send(Event::Handshake { ask: handshake, deck: initial, load: Load::Loaded, starts: Some(start) });
            sim.drive();
            sim.intent(new_project.clone());
            sim.inspect(|_| {});
            sim.apply(|cmd| matches!(cmd, Cmd::AddProject { .. }));
            sim.save();
            let folder = sim.state.world.projects[&elsewhere()].folders[0].id.clone();
            sim.facts(|facts| {
                let mut row = root_facts().projects.remove(&elsewhere()).unwrap();
                row.folders = starts_at(&folder, "/b");
                facts.projects.insert(elsewhere(), row);
            });
            sim.intent(first_team.clone());
            sim.drive();
            sim.state.world.members(&team("b"))[0]
        })),
        ("the member of a team being retried, git making its checkout again", (W::Live, T::Creating, P::Live), Box::new(move |sim| {
            sim.intent(worktree());
            applied_unsaved(sim);
            let TeamAt::Creating { op, .. } = sim.state.world.teams[&team("n")].at else { panic!("its checkout is being made") };
            sim.send(Event::Created { op, result: Err(CreateError::Refused("refused".into())) });
            sim.drive_leaving(&|_| false);
            sim.intent(Intent::Retry { project: test_project_id(), team: team("n") });
            applied_unsaved(sim);
            sim.state.world.members(&team("n"))[0]
        })),
    ];
    for (case, expected, arrange) in cases {
        let mut sim = Sim::booted();
        let pane = arrange(&mut sim);
        let shown = snapshot(&sim.state);
        let row = sim.state.world.panes[&pane].clone();
        let reading = (shown.projects[&row.project], shown.teams[&row.team], shown.panes[&pane]);
        assert_eq!(reading, expected, "{case}: the case shows what it names");
        let live = matches!(reading, (W::Live, T::Live, P::Live | P::Suspended));
        let ask = sim.next_ask();
        if sim.state.starts.facts.is_some() {
            let refusal = launch::lease_refusal(&snapshot::Reading::live(&sim.state), &row.project, Some(&LaunchOwner::Pane { pane }), Some(&Dir::new("/elsewhere")));
            assert_eq!(refusal.is_none(), live, "{case}: {refusal:?}");
            continue;
        }
        sim.send(Event::Lease { ask, lease: LeaseAsk::Launch { project: row.project.clone(), owner: LaunchOwner::Pane { pane }, dir: Some(Dir::new("/elsewhere")) } });
        let answer = sim.answer(ask).expect("an answer");
        assert_eq!(matches!(answer, Answer::Leased { .. }), live, "{case}: {answer:?}");
    }
}

#[test]
fn a_permit_revoked_by_its_timer_admits_nothing_but_one_admitted_before_stands() {
    let mut sim = Sim::booted();
    let Answer::Leased { permit } = lease(&mut sim, 1, "/wt/kd-app-1") else { panic!() };
    assert!(sim.timers().contains(&Event::Timer(Timer::Permit { permit })));
    sim.send(Event::Timer(Timer::Permit { permit }));
    assert_eq!(admit(&mut sim, permit, 1, "/wt/kd-app-1"), Answer::refused(Refusal::NotFound));

    let Answer::Leased { permit } = lease(&mut sim, 3, "/repo") else { panic!() };
    assert!(matches!(admit(&mut sim, permit, 3, "/repo"), Answer::Admitted { .. }));
    sim.send(Event::Timer(Timer::Permit { permit }));
    assert_eq!(sim.state.attempts.len(), 1, "an admission before the revocation stands");
}

#[test]
fn a_close_revokes_unspent_permits_and_takes_admitted_launches_to_the_start_boundary() {
    let mut sim = Sim::booted();
    let Answer::Leased { permit: unspent } = lease(&mut sim, 1, "/wt/kd-app-1") else { panic!() };
    let Answer::Leased { permit } = lease(&mut sim, 2, "/wt/kd-app-1") else { panic!() };
    let Answer::Admitted { attempt } = admit(&mut sim, permit, 2, "/wt/kd-app-1") else { panic!() };
    sim.close(disband("1", Consent::default()));
    assert_eq!(admit(&mut sim, unspent, 1, "/wt/kd-app-1"), Answer::refused(Refusal::TargetLeaving), "the target is taken");
    for _ in 0..3 {
        sim.write_journals();
        sim.apply(|_| true);
        sim.save();
    }
    let op = *sim.state.ops.keys().next().unwrap();
    assert!(!sim.state.permits.contains_key(&unspent), "revoked");
    assert!(sim.owed().contains(&Effect::Cancel { op, attempts: vec![attempt] }));
    // The process exists: the close waits for its session, then stops it.
    sim.send(Event::Cancelled { op, started: vec![attempt] });
    assert!(sim.timers().contains(&Event::Timer(Timer::Registration { op })));
    let session = sim.appear(LaunchOwner::Pane { pane: PaneId(2) }, Some(attempt), Some("/wt/kd-app-1"));
    assert!(sim.owed().contains(&Effect::Stop { session }));
    sim.drive();
    assert!(sim.state.ops.is_empty());
}

#[test]
fn a_session_that_shows_up_after_its_close_is_stopped_at_once() {
    let mut sim = Sim::booted();
    sim.intent(close_agent(2));
    sim.drive();
    let session = sim.appear(LaunchOwner::Pane { pane: PaneId(2) }, None, Some("/wt/kd-app-1"));
    assert!(sim.owed().contains(&Effect::Stop { session }));
}

#[test]
fn a_registration_timeout_does_not_free_a_suspension_until_the_original_attempt_is_accounted_for() {
    let mut sim = Sim::booted();
    let Answer::Leased { permit } = lease(&mut sim, 2, "/wt/kd-app-1") else { panic!() };
    let Answer::Admitted { attempt } = admit(&mut sim, permit, 2, "/wt/kd-app-1") else { panic!() };
    let restart = sim.intent(sim.restart_request(PaneId(2), RestartMode::Resume));
    assert_eq!(sim.refusal(restart), Some(Refusal::Busy));
    let suspend = sim.intent(Intent::Suspend { project: test_project_id(), pane: PaneId(2) });
    let op = *sim.state.ops.keys().next().unwrap();
    let cancel = Effect::Cancel { op, attempts: vec![attempt] };
    for _ in 0..3 {
        if sim.owed().contains(&cancel) {
            break;
        }
        sim.write_journals();
        sim.apply(|_| true);
        sim.save();
    }
    assert!(sim.owed().contains(&cancel), "{:?}", sim.owed());
    sim.send(Event::Cancelled { op, started: vec![attempt] });
    assert!(sim.timers().contains(&Event::Timer(Timer::Registration { op })));
    sim.send(Event::Timer(Timer::Registration { op }));
    sim.drive();
    assert!(matches!(sim.answer(suspend), Some(Answer::Accepted { .. })));
    assert!(sim.state.ops.contains_key(&op) && sim.state.attempts.contains_key(&attempt));
    assert!(!sim.timers().contains(&Event::Timer(Timer::Registration { op })));
    assert!(matches!(lease(&mut sim, 2, "/wt/kd-app-1"), Answer::Refused { .. }));
    // A duplicated cancellation and unrelated registration cannot discharge it.
    sim.send(Event::Cancelled { op, started: vec![] });
    let other = sim.appear(LaunchOwner::Pane { pane: PaneId(1) }, Some(attempt), Some("/wt/kd-app-1"));
    sim.send(Event::SessionAppeared { session: other, attempt: Some(attempt), owner: LaunchOwner::Pane { pane: PaneId(2) }, dir: Some(Dir::new("/wt/kd-app-1")) });
    assert!(sim.state.attempts.contains_key(&attempt));
    sim.send(Event::NotStarted { attempt });
    sim.drive();
    assert!(sim.state.ops.is_empty());
    let Answer::Leased { permit } = lease(&mut sim, 2, "/wt/kd-app-1") else { panic!("the pane launches again") };
    assert!(matches!(admit(&mut sim, permit, 2, "/wt/kd-app-1"), Answer::Admitted { .. }));
}

#[test]
fn a_late_session_must_confirm_exit_before_its_checkout_is_removed() {
    let mut sim = Sim::booted();
    let Answer::Leased { permit } = lease(&mut sim, 2, "/wt/kd-app-1") else { panic!() };
    let Answer::Admitted { attempt } = admit(&mut sim, permit, 2, "/wt/kd-app-1") else { panic!() };
    sim.close(disband("1", consent_for_team_1()));
    let op = *sim.state.ops.keys().next().unwrap();
    let cancel = Effect::Cancel { op, attempts: vec![attempt] };
    for _ in 0..3 {
        if sim.owed().contains(&cancel) {
            break;
        }
        sim.write_journals();
        sim.apply(|_| true);
        sim.save();
    }
    sim.send(Event::Cancelled { op, started: vec![attempt] });
    sim.send(Event::Timer(Timer::Registration { op }));
    sim.drive();
    assert!(sim.state.ops.contains_key(&op));
    assert!(!sim.cleaned.iter().any(|how| matches!(how, Clean::Checkout { .. })));
    let late = sim.appear(LaunchOwner::Pane { pane: PaneId(2) }, Some(attempt), Some("/wt/kd-app-1"));
    assert!(sim.owed().contains(&Effect::Stop { session: late }));
    sim.send(Event::SessionUnconfirmed { session: late });
    assert!(!sim.owed().iter().any(|effect| matches!(effect, Effect::Clean { .. })) && released(&sim).is_empty());
    sim.send(Event::SessionEnded { session: late });
    sim.drive();
    assert!(sim.cleaned.iter().any(|how| matches!(how, Clean::Checkout { .. })));
    assert!(sim.state.ops.is_empty());
}

#[test]
fn a_checkout_with_a_launch_admitted_into_it_is_not_unheld() {
    let mut sim = Sim::booted();
    let owner = LaunchOwner::Plugin { plugin: "run".into(), project: test_project_id() };
    let dir = Dir::new("/wt/kd-app-old");
    let ask = sim.next_ask();
    sim.send(Event::Lease { ask, lease: LeaseAsk::Launch { project: test_project_id(), owner: owner.clone(), dir: Some(dir.clone()) } });
    let Some(Answer::Leased { permit }) = sim.answer(ask) else { panic!() };
    let ask = sim.next_ask();
    sim.send(Event::Admit { ask, permit, owner: owner.clone(), dir: Some(dir.clone()) });
    let Some(Answer::Admitted { attempt }) = sim.answer(ask) else { panic!() };
    // Admitted, not yet a session: the process may cross into it any moment.
    // The worktree table hears the same hold the removal meets.
    assert_eq!(super::queries::claims(&sim.state, &dir), vec![super::queries::Claim::Launch { attempt }]);
    let remove = sim.intent(Intent::RemoveUnheld { folder_id: "root".into(), selection: Some("selected".into()), project: test_project_id(), path: dir.clone(), tag: None, discard: false });
    assert_eq!(sim.refusal(remove), Some(Refusal::Busy));
    // Once the launch is a session and over, the folder is free.
    let session = sim.appear(owner, Some(attempt), Some("/wt/kd-app-old"));
    sim.send(Event::SessionEnded { session });
    let remove = sim.intent(Intent::RemoveUnheld { folder_id: "root".into(), selection: Some("selected".into()), project: test_project_id(), path: dir, tag: None, discard: false });
    assert_eq!(sim.refusal(remove), None);
}

/// What the person agreed to lose rides an unheld removal to its checkout
/// step: asked without it, the step may not discard what the checkout holds
/// uncommitted. An entry written before it was kept reads as not.
#[test]
fn an_unheld_removal_carries_whether_its_uncommitted_work_may_go() {
    for discard in [false, true] {
        let mut sim = Sim::booted();
        let dir = Dir::new("/wt/kd-app-old");
        let mut receipt = owned(9);
        receipt.ticket.path = dir.clone();
        sim.state.receipts.push(receipt.clone());
        sim.intent(Intent::RemoveUnheld { folder_id: "root".into(), selection: Some("selected".into()), project: test_project_id(), path: dir.clone(), tag: None, discard });
        sim.drive();
        assert!(sim.disk.is_empty() && sim.state.receipts.contains(&receipt), "its branch is still there");
        assert!(sim.cleaned.iter().any(|how| matches!(how, Clean::Unheld { target }
            if target.repo == Dir::new("/repo") && target.path == dir && target.discard == discard && target.selection == "selected")), "{:?}", sim.cleaned);
    }
    let old: Work = serde_json::from_str(r#"{"kind":"removeUnheld","path":"/wt/x","tag":null}"#).unwrap();
    assert!(matches!(old, Work::RemoveUnheld { folder_id: None, selection: None, discard: false, .. }), "{old:?}");
}

/// A checkout the removal could not take — found dirty, say, with nothing
/// agreed to lose — is said, as a close says one, and the removal ends: the
/// person decides again, and their next ask is not held off by this one.
#[test]
fn an_unheld_checkout_that_would_not_go_is_said_and_the_removal_ends() {
    let mut sim = Sim::booted();
    let dir = Dir::new("/wt/kd-app-old");
    sim.intent(Intent::RemoveUnheld { folder_id: "root".into(), selection: Some("selected".into()), project: test_project_id(), path: dir.clone(), tag: None, discard: false });
    sim.drive_with(&failing(|how| matches!(how, Clean::Unheld { .. })));
    assert!(sim.carried.iter().any(|cmd| matches!(cmd, Cmd::WorktreeNotDeleted { path, .. } if *path == dir)), "no notice: {:?}", sim.carried);
    assert!(sim.state.ops.values().all(|op| !matches!(op.kind, Kind::RemoveUnheld(_))), "ended, not owed: {:?}", sim.state.ops);
    let again = sim.intent(Intent::RemoveUnheld { folder_id: "root".into(), selection: Some("selected".into()), project: test_project_id(), path: dir.clone(), tag: None, discard: true });
    assert_eq!(sim.refusal(again), None);
    sim.drive();
    assert!(sim.cleaned.iter().any(|how| matches!(how, Clean::Unheld { target } if target.path == dir && target.discard)));
}

fn two_roots() -> DeckFacts {
    let mut facts = deck();
    facts.projects[0].folders = vec![plain("root", "/repo", Some("/repo/.git")), plain("second", "/second", Some("/second/.git"))];
    facts
}

#[test]
fn all_project_roots_protect_creation_and_cleanup_without_sharing_branch_names() {
    let mut facts = two_roots();
    facts.projects[0].teams.push(TeamFacts {
        common: None,
        id: team("second"), at: TeamAtFacts::Attached { cwd: Dir::new("/second"), branch: Some("topic".into()) },
    });
    let mut sim = Sim::new(Vec::new());
    sim.state.receipts.push(owned(1));
    let mut starts = root_facts();
    starts.projects.get_mut(&test_project_id()).unwrap().teams.insert(
        team("second"), start::StartDirectory { cwd: "/second".into(), assigned_at: Revision(0), source: None },
    );
    let ask = sim.next_ask();
    sim.send(Event::Handshake { ask, deck: facts, load: Load::Loaded, starts: Some(starts) });
    sim.drive();
    let generation = sim.state.live_roots().0[&test_project_id()].teams[&team("second")].generation;
    let ask = sim.next_ask();
    let claim = keepdeck_lifecycle_api::BranchClaim { names: vec!["topic".into()], ..Default::default() };
    sim.send(Event::BeginRootWrite { ask, project: test_project_id(), team: Some(team("second")), folder_id: None, generation, registration: None, claim });
    assert_eq!(sim.refusal(ask), Some(Refusal::LocationHeld));
    let preview = queries::preview_owner(&sim.state, &consent_for_team_1().folders[0]).unwrap().1;
    assert!(preview.repositories.contains(&Dir::new("/second")));
    let place = Place { path: Dir::new("/wt/topic"), branch: "topic".into() };
    assert_eq!(queries::check(&sim.state, &test_project_id(), "root", &place), None);
    let nested = Place { path: Dir::new("/second/src"), ..place };
    assert!(queries::check(&sim.state, &test_project_id(), "root", &nested).is_some());
    sim.close(disband("1", consent_for_team_1()));
    sim.drive();
    assert!(sim.cleaned.iter().any(|how| matches!(how, Clean::Checkout { protected, .. }
        if protected.paths.contains(&Dir::new("/second")) && protected.repositories.contains(&Dir::new("/second")))));
}

#[test]
fn an_unheld_removal_stays_on_the_selected_project_folder_through_restart() {
    let mut sim = Sim::booted_with(two_roots(), Vec::new());
    sim.drive();
    let request = |folder: &str, path: &str| Intent::RemoveUnheld {
        project: test_project_id(), folder_id: folder.into(), path: Dir::new(path),
        tag: None, discard: false, selection: Some("shown".into()),
    };
    let missing = sim.intent(request("missing", "/wt/orphan"));
    assert_eq!(sim.refusal(missing), Some(Refusal::NotFound));
    let busy = sim.intent(request("root", "/second"));
    assert_eq!(sim.refusal(busy), Some(Refusal::Busy));
    let listing = queries::unheld_protection(&sim.state, &Dir::new("/second")).unwrap();
    assert!(listing.paths.contains(&Dir::new("/second")));
    assert!(listing.repositories.contains(&Dir::new("/repo")));
    sim.intent(request("second", "/wt/orphan"));
    sim.flush_journals();
    let entry = sim.disk.values().next().unwrap().clone();
    let mut restored = Sim::booted_with(two_roots(), vec![entry.clone()]);
    restored.drive();
    assert!(restored.cleaned.iter().any(|how| matches!(how, Clean::Unheld { target }
        if target.repo == Dir::new("/second") && target.common == Some(Dir::new("/second/.git"))
        && target.selection == "shown" && target.protected.paths.contains(&Dir::new("/repo")))));
    let mut rebound = two_roots();
    rebound.projects[0].folders[1].id = "replacement".into();
    let mut moved = two_roots();
    moved.projects[0].folders[1].path = Dir::new("/elsewhere");
    for facts in [deck(), rebound, moved] {
        let mut detached = Sim::booted_with(facts, vec![entry.clone()]);
        detached.drive();
        assert_eq!(detached.disk[&entry.op], entry);
        assert!(!detached.cleaned.iter().any(|how| matches!(how, Clean::Unheld { .. })));
    }
}

#[test]
fn an_unheld_tag_must_be_durable_before_the_selected_checkout_can_go() {
    let path = Dir::new("/wt/orphan");
    let mut sim = Sim::booted();
    let request = |selection| Intent::RemoveUnheld {
        folder_id: "root".into(), project: test_project_id(), path: path.clone(), tag: Some("keep".into()), discard: true, selection,
    };
    let legacy = sim.intent(request(None));
    assert_eq!(sim.refusal(legacy), Some(Refusal::NotFound));
    sim.intent(request(Some("shown".into())));
    sim.flush_journals();
    let op = *sim.disk.keys().next().unwrap();
    let tag = Step::Tag { path: path.clone(), name: "keep".into() };
    let checkout = Step::Checkout { path: path.clone() };
    sim.send(Event::StepDone { slot: None, attempt: 0, op, step: checkout.clone(), result: Ok(()) });
    assert!(sim.owed().iter().any(|e| matches!(e, Effect::Clean { how: Clean::TagHead { target }, .. } if target.selection == "shown")));
    sim.send(Event::StepDone { slot: None, attempt: 0, op, step: tag.clone(), result: Ok(()) });
    assert!(!sim.owed().iter().any(|e| matches!(e, Effect::Clean { .. })));
    sim.flush_journals();
    // A previous build recorded the exact checkout but no folder ID.
    let mut legacy = sim.disk[&op].clone();
    let Work::RemoveUnheld { folder_id, .. } = &mut legacy.work else { unreachable!() };
    *folder_id = None;
    let entry: Entry = serde_json::from_slice(&serde_json::to_vec(&legacy).unwrap()).unwrap();
    assert_eq!(entry.done, vec![tag.clone()]);
    let mut restored = Sim::booted_with(two_roots(), vec![entry]);
    restored.send(Event::StepDone { slot: None, attempt: 0, op, step: tag, result: Err("late".into()) });
    assert!(super::create::reserved(&restored.state, &Dir::new("/wt/orphan/src")));
    restored.drive();
    assert!(restored.cleaned.iter().any(|how| matches!(how, Clean::Unheld { target }
        if target.repo == Dir::new("/repo") && target.selection == "shown" && target.tag.as_deref() == Some("keep") && target.discard)));
    assert!(!restored.cleaned.iter().any(|how| matches!(how, Clean::TagHead { .. })));
    assert!(restored.disk.is_empty());
}

/// A stored repo and even explicit consent to discard say nothing about
/// which checkout is at that path on the next launch.
#[test]
fn a_restored_removal_never_borrows_a_root_or_removes_a_replacement() {
    let unheld = |op: u64, repo: Option<&str>| Entry {
        op: OpId(op),
        project: ProjectId("ws-gone".into()),
        work: Work::RemoveUnheld { folder_id: None, selection: None, path: Dir::new("/wt/orphan"), tag: None, repo: repo.map(Dir::new), discard: false },
        joined: vec![],
        commands: vec![],
        done: vec![],
    };
    let mut old = unheld(4, None);
    old.project = test_project_id();
    let mut complete = unheld(5, Some("/repo"));
    complete.done.push(Step::Checkout { path: Dir::new("/wt/orphan") });
    let mut legacy = unheld(6, Some("/repo"));
    legacy.project = test_project_id();
    let pending = [unheld(3, Some("/repo")), old, legacy];
    let mut sim = Sim::booted_with(deck(), vec![pending[0].clone(), pending[1].clone(), pending[2].clone(), complete]);
    sim.drive();
    assert!(!sim.cleaned.iter().any(|how| matches!(how, Clean::Checkout { .. } | Clean::Unheld { .. } | Clean::TagHead { .. })));
    assert_eq!(sim.disk.into_values().collect::<Vec<_>>(), pending);
}

#[test]
fn two_permits_for_one_pane_admit_only_one_launch() {
    let mut sim = Sim::booted();
    let Answer::Leased { permit: first } = lease(&mut sim, 1, "/wt/kd-app-1") else { panic!() };
    let Answer::Leased { permit: second } = lease(&mut sim, 1, "/wt/kd-app-1") else { panic!("both leased before either is spent") };
    assert!(matches!(admit(&mut sim, first, 1, "/wt/kd-app-1"), Answer::Admitted { .. }));
    assert_eq!(admit(&mut sim, second, 1, "/wt/kd-app-1"), Answer::refused(Refusal::Busy));
    assert_eq!(sim.state.attempts.len(), 1);
}

#[test]
fn a_pane_gets_no_second_launch_while_its_last_session_is_still_alive() {
    let mut sim = Sim::booted();
    let session = sim.appear(LaunchOwner::Pane { pane: PaneId(3) }, None, Some("/repo"));
    assert_eq!(lease(&mut sim, 3, "/repo"), Answer::refused(Refusal::Busy));
    sim.send(Event::SessionEnded { session });
    assert!(matches!(lease(&mut sim, 3, "/repo"), Answer::Leased { .. }));
}

#[test]
fn without_the_sessions_machine_nothing_launches_and_stops_count_as_unconfirmed() {
    let mut sim = Sim::booted();
    sim.appear(LaunchOwner::Pane { pane: PaneId(2) }, None, Some("/wt/kd-app-1"));
    sim.intent(close_agent(2));
    for _ in 0..3 {
        sim.write_journals();
        sim.apply(|_| true);
        sim.save();
    }
    let session = sim.state.sessions.latest().unwrap();
    sim.send(Event::SessionsGone);
    assert_eq!(lease(&mut sim, 3, "/repo"), Answer::refused(Refusal::SessionsDown));
    assert_eq!(sim.state.sessions[&session].state, SessionState::Unconfirmed);
    assert!(!sim.state.ops.is_empty() && released(&sim).is_empty());
    sim.send(Event::SessionEnded { session });
    sim.drive();
    assert!(sim.state.ops.is_empty());
}

// ---------------------------------------------------------------- places and ids

#[test]
fn the_first_free_place_skips_what_the_disk_holds_and_two_creations_get_two_numbers() {
    let mut sim = Sim::booted();
    let create = |name: &str| Intent::CreateTeam { project: test_project_id(), team: team(name), site: Site::New { place: None, base: None, source: from_root() }, draft: draft(), members: vec![] };
    sim.intent(create("a"));
    sim.intent(create("b"));
    let probes: Vec<(OpId, Dir)> = sim
        .owed()
        .into_iter()
        .filter_map(|effect| match effect {
            Effect::Probe { op, path, .. } => Some((op, path)),
            _ => None,
        })
        .collect();
    assert_eq!(probes.iter().map(|(_, path)| path.clone()).collect::<Vec<_>>(), [Dir::new("/wt/kd-app-2"), Dir::new("/wt/kd-app-3")]);
    // The disk holds 2: the first asks again past it, and past 3, which the
    // other one is asking about.
    sim.send(planned(probes[0].0, probes[0].1.clone(), true));
    let next = sim.owed().into_iter().find_map(|effect| match effect {
        Effect::Probe { op, path, .. } if op == probes[0].0 => Some(path),
        _ => None,
    });
    assert_eq!(next, Some(Dir::new("/wt/kd-app-4")));
}

/// Two projects may be one repository: a place one holds is not given to
/// the other.
#[test]
fn a_place_held_in_one_project_is_not_given_in_another() {
    let mut facts = deck();
    facts.projects.push(ProjectFacts {
        folders: vec![plain("root", "/repo", None)],
        mark: None,
        id: ProjectId("ws-b".into()),
        name: "app".into(),
        worktree_base: Some(Dir::new("/wt")),
        archived: false,
        archiving: false,
        teams: vec![],
        panes: vec![],
    });
    let mut sim = Sim::booted_with(facts, Vec::new());
    sim.drive();
    let other = ProjectId("ws-b".into());
    // A creation still probing in the first project holds its candidate.
    sim.intent(Intent::CreateTeam { project: test_project_id(), team: team("n"), site: Site::New { place: None, base: None, source: from_root() }, draft: draft(), members: vec![] });
    sim.write_journals();
    sim.intent(Intent::CreateTeam { project: other.clone(), team: team("m"), site: Site::New { place: None, base: None, source: from_root() }, draft: draft(), members: vec![] });
    sim.write_journals();
    let probed: Vec<Dir> = sim
        .owed()
        .into_iter()
        .filter_map(|effect| match effect {
            Effect::Probe { path, .. } => Some(path),
            _ => None,
        })
        .collect();
    assert_eq!(probed.len(), 2, "{probed:?}");
    assert_ne!(probed[0], probed[1], "one place, given once");
    assert!(!probed.contains(&Dir::new("/wt/kd-app-1")), "team-1's folder, held in the other project");
    let typed = Place { path: Dir::new("/wt/kd-app-1"), branch: "fresh".into() };
    assert!(super::queries::check(&sim.state, &other, "root", &typed).is_some(), "a typed place meets the same rule");
}

/// A branch name is unique within its repository: another checkout of the
/// same one is held to it, an unrelated repository is not.
#[test]
fn a_branch_is_held_within_its_repository_and_not_across_unrelated_ones() {
    let mut facts = deck();
    facts.projects[0].folders[0].common = Some(Dir::new("/repo/.git"));
    let project = |id: &str, cwd: &str, repo: &str| ProjectFacts {
        folders: vec![plain("root", cwd, Some(repo))],
        mark: None,
        id: ProjectId(id.into()),
        name: "app".into(),
        worktree_base: Some(Dir::new("/elsewhere")),
        archived: false,
        archiving: false,
        teams: vec![],
        panes: vec![],
    };
    facts.projects.push(project("ws-b", "/other", "/other/.git"));
    facts.projects.push(project("ws-c", "/wt/kd-app-9", "/repo/.git"));
    let mut sim = Sim::booted_with(facts, Vec::new());
    sim.drive();
    sim.state.world.projects.get_mut(&test_project_id()).unwrap().base = None;
    let (_, suggested) = super::queries::suggest(&sim.state, &test_project_id(), "root", 1).unwrap();
    assert_eq!(suggested.path, Dir::new("/kd-app-2"));
    // team-1 of the first project stands on kd/app/1.
    let typed = Place { path: Dir::new("/elsewhere/kd-app-x"), branch: "kd/app/1".into() };
    assert_eq!(super::queries::check(&sim.state, &ProjectId("ws-b".into()), "root", &typed), None, "an unrelated repository's branch");
    assert_eq!(
        super::queries::check(&sim.state, &ProjectId("ws-c".into()), "root", &typed),
        Some(super::queries::PlaceHeld::Team),
        "another checkout of the same repository"
    );

    let mut typed = typed;
    typed.branch = "review".into();
    let mut new = typed.clone();
    new.path = Dir::new("/new");
    sim.intent(Intent::CreateTeam {
        project: test_project_id(), team: team("pending"), members: vec![], draft: draft(),
        site: Site::New { place: Some(new), base: None, source: from_root() },
    });
    let (op, path) = sim.owed().into_iter().find_map(|e| match e {
        Effect::Probe { op, path, .. } => Some((op, path)),
        _ => None,
    }).unwrap();
    sim.send(planned(op, path, false));
    assert_eq!(super::queries::check(&sim.state, &ProjectId("ws-b".into()), "root", &typed), None);
    assert!(super::queries::check(&sim.state, &ProjectId("ws-c".into()), "root", &typed).is_some());
    sim.flush_journals();
    assert!(matches!(&sim.disk[&op].work, Work::Create { team: owner, ticket }
        if *owner == team("pending") && ticket.plan.is_some() && ticket.birth.is_none()));
}

/// Two more projects: one of an unrelated repository, one another checkout
/// of the first's.
fn beside_another_and_a_twin(facts: &mut DeckFacts) -> (ProjectId, ProjectId) {
    let project = |id: &str, cwd: &str, repo: &str| ProjectFacts {
        folders: vec![plain("root", cwd, Some(repo))],
        mark: None,
        id: ProjectId(id.into()),
        name: "other".into(),
        worktree_base: Some(Dir::new("/elsewhere")),
        archived: false,
        archiving: false,
        teams: vec![],
        panes: vec![],
    };
    facts.projects.push(project("ws-b", "/other", "/other/.git"));
    facts.projects.push(project("ws-c", "/wt/kd-app-9", "/repo/.git"));
    (ProjectId("ws-b".into()), ProjectId("ws-c".into()))
}

/// A closed project's cleanup still owes a branch, and its row is gone:
/// the close keeps its repository with the reservation, so the branch stays
/// held for another checkout of that repository, and an unrelated one is
/// free of it.
#[test]
fn a_branch_a_closed_projects_cleanup_still_owes_stays_held_within_its_repository_without_its_row() {
    let mut facts = deck();
    facts.projects[0].folders[0].common = Some(Dir::new("/repo/.git"));
    let (other, twin) = beside_another_and_a_twin(&mut facts);
    let mut sim = Sim::booted_with(facts, Vec::new());
    sim.drive();
    let typed = Place { path: Dir::new("/elsewhere/kd-other-1"), branch: "kd/app/1".into() };
    assert_eq!(super::queries::check(&sim.state, &other, "root", &typed), None, "an unrelated repository's branch, while it lives");
    let whole = Intent::CloseProject { project: test_project_id(), consent: Consent::default() };
    let asked = shown(&sim, &whole);
    sim.intent(Intent::CloseProject { project: test_project_id(), consent: Consent { stops: asked.stops, folders: asked.folders, tickets: asked.creations } });
    let branch = Step::Branch { repo: Dir::new("/repo"), name: "kd/app/1".into() };
    for _ in 0..20 {
        sim.write_journals();
        for effect in sim.owed() {
            let event = match effect {
                Effect::ReadBranches { op, path, .. } => sim.observed_branches(op, path),
                Effect::Stop { session, .. } => Event::SessionEnded { session },
                // The branch's step is still owed.
                Effect::Clean { step, .. } if step == branch => continue,
                Effect::Clean { op, slot, step, .. } => Event::StepDone { slot, attempt: 0, op, step, result: Ok(()) },
                _ => continue,
            };
            sim.send(event);
        }
        sim.apply(|_| true);
        sim.save();
    }
    assert!(!sim.state.world.projects.contains_key(&test_project_id()), "the closed project's row is gone");
    assert!(super::queries::check(&sim.state, &twin, "root", &typed).is_some(), "its owed branch is still held in its repository");
    assert_eq!(super::queries::check(&sim.state, &other, "root", &typed), None, "and not in an unrelated one");
    let op = *sim.state.ops.keys().next().unwrap();
    assert!(matches!(&sim.disk[&op].work, Work::Close { space: Some(space), .. } if *space == Dir::new("/repo/.git")), "kept on disk");
}

/// The same reservation restored from its entry after the project's row
/// went: its branches — the plan's, and the consent's before a plan is
/// read — are counted by the repository the entry keeps.
#[test]
fn a_restored_close_holds_its_branches_by_the_repository_its_entry_keeps() {
    let mut facts = deck();
    let (other, twin) = beside_another_and_a_twin(&mut facts);
    facts.projects.remove(0);
    let close = Entry {
        op: OpId(7),
        project: test_project_id(),
        work: Work::Close {
            progress: Default::default(),
            target: Target::Project,
            teams: vec![team("1")],
            panes: vec![],
            consent: consent_for_team_1(),
            removals: vec![serde_json::from_value(json!({
                "repo": "/repo", "path": "/wt/kd-app-1", "branches": ["feature"],
                "tips": { "feature": "a".repeat(40) }
            })).unwrap()],
            space: Some(Dir::new("/repo/.git")),
        },
        joined: vec![],
        commands: vec![],
        done: vec![],
    };
    let mut old = serde_json::to_value(&close).unwrap();
    old["work"].as_object_mut().unwrap().remove("progress");
    let mut legacy: Entry = serde_json::from_value(old).unwrap();
    if let Work::Close { space, .. } = &mut legacy.work {
        *space = Some(Dir::new("/repo"));
    }
    // A long legacy reflog must reach a choice without exhausting settlement.
    let mut many = legacy.clone();
    if let Work::Close { removals, .. } = &mut many.work {
        removals[0].branches = (0..100).map(|i| format!("feature/{i}")).collect();
        many.done.push(Step::Checkout { path: removals[0].path.clone() });
    }
    let mut replay = Sim::booted_with(facts.clone(), vec![many]);
    replay.drive();
    assert!(!replay.warnings().iter().any(|w| matches!(w, Warning::NotSettled { .. })));
    assert_eq!(snapshot(&replay.state).close_failures.unwrap()[0].failures.len(), 100);

    // Two old checkout reflogs could list the same branch. Once both
    // checkouts have gone there is still just one refused deletion.
    let mut shared = legacy.clone();
    if let Work::Close { removals, .. } = &mut shared.work {
        let mut second = removals[0].clone();
        second.path = owned(2).ticket.path;
        removals.push(second);
        shared.done.extend(removals.iter().map(|r| Step::Checkout { path: r.path.clone() }));
    }
    let mut replay = Sim::booted_with(facts.clone(), vec![shared.clone()]);
    replay.drive();
    let failure = snapshot(&replay.state).close_failures.unwrap().remove(0);
    assert!(failure.can_resolve);
    assert_eq!(failure.failures, [CloseGitFailure::Branch { repo: Dir::new("/repo"), name: "feature".into(), reason: CloseGitReason::Unknown }]);
    let keep = replay.intent(resolve_close(&failure, CloseAction::Keep));
    replay.drive();
    assert_eq!(replay.accepted_op(keep), failure.op);
    assert!(replay.disk.is_empty());

    // The first checkout still stands. A retry recorded just before
    // another crash must not free the shared branch for deletion.
    shared.done.remove(0);
    let mut replay = Sim::booted_with(facts.clone(), vec![shared]);
    replay.drive();
    let failure = snapshot(&replay.state).close_failures.unwrap().remove(0);
    let retry = replay.intent(resolve_close(&failure, CloseAction::Retry));
    replay.write_journals();
    assert_eq!(replay.accepted_op(retry), failure.op);
    let mut replay = Sim::booted_with(facts.clone(), replay.disk.into_values().collect());
    replay.drive_with(&|how| {
        assert!(!matches!(how, Clean::BranchAt { .. } | Clean::Checkout { .. }));
        Ok(())
    });
    assert!(snapshot(&replay.state).close_failures.unwrap()[0].can_resolve);

    let mut old = Sim::booted_with(facts.clone(), vec![legacy]);
    assert!(held_in(&old.state, &twin).holds_branch("feature"), "fallback cwd does not identify a repository");
    old.drive();
    let failure = snapshot(&old.state).close_failures.unwrap().remove(0);
    assert!(failure.can_resolve && failure.name.is_none());
    assert_eq!(failure.failures, [CloseGitFailure::Checkout { path: Dir::new("/wt/kd-app-1"), reason: CloseGitReason::Unknown }]);
    let mut sim = Sim::booted_with(facts, vec![close]);
    assert!(sim.state.ops.contains_key(&OpId(7)), "restored, its cleanup owed");
    for branch in ["feature", "kd/app/1"] {
        let typed = Place { path: Dir::new("/elsewhere/kd-other-1"), branch: branch.into() };
        assert!(super::queries::check(&sim.state, &twin, "root", &typed).is_some(), "{branch}: held in its repository");
        assert_eq!(super::queries::check(&sim.state, &other, "root", &typed), None, "{branch}: not in an unrelated one");
    }
    sim.drive();
    assert!(sim.state.ops[&OpId(7)].owed);
    assert!(!sim.cleaned.iter().any(|step| matches!(step, Clean::Checkout { .. } | Clean::BranchAt { .. })), "a legacy tip cannot identify a checkout or branch");
}

#[test]
fn a_place_typed_by_hand_meets_the_same_rule_and_is_refused_not_moved() {
    let mut sim = Sim::booted();
    let manual = Site::New { place: Some(Place { path: Dir::new("/wt/kd-app-1"), branch: "mine".into() }), base: None, source: from_root() };
    let ask = sim.intent(Intent::CreateTeam { project: test_project_id(), team: team("m"), site: manual, draft: draft(), members: vec![] });
    assert_eq!(sim.refusal(ask), Some(Refusal::LocationHeld), "team-1's folder");
    let manual = Site::New { place: Some(Place { path: Dir::new("/wt/free"), branch: "mine".into() }), base: None, source: from_root() };
    let ask = sim.intent(Intent::CreateTeam { project: test_project_id(), team: team("m"), site: manual, draft: draft(), members: vec![] });
    let (op, path) = sim.owed().into_iter().find_map(|effect| match effect {
        Effect::Probe { op, path, .. } => Some((op, path)),
        _ => None,
    }).unwrap();
    sim.send(planned(op, path, true));
    assert_eq!(sim.refusal(ask), Some(Refusal::LocationHeld), "the disk holds it");
}

#[test]
fn pane_numbers_start_above_the_deck_and_the_journal_and_never_come_back_in_a_launch() {
    let entry = Entry {
        op: OpId(4),
        project: test_project_id(),
        work: Work::Close { progress: Default::default(), target: Target::Agent { pane: PaneId(40) }, teams: vec![], panes: vec![PaneId(40)], consent: Consent::default(), removals: vec![], space: None },
        joined: vec![],
        commands: vec![],
        done: vec![],
    };
    let mut sim = Sim::booted_with(deck(), vec![entry]);
    sim.drive();
    let ask = sim.intent(seat("1"));
    sim.drive();
    let Some(Answer::Accepted { minted, .. }) = sim.answer(ask) else { panic!() };
    assert_eq!(minted.panes, [PaneId(41)], "above the journal's 40");
    // Close it: its number is not issued again.
    sim.intent(close_agent(41));
    sim.drive();
    let ask = sim.intent(seat("1"));
    sim.drive();
    let Some(Answer::Accepted { minted, .. }) = sim.answer(ask) else { panic!() };
    assert_eq!(minted.panes, [PaneId(42)]);
}

#[test]
fn a_new_team_or_project_id_already_taken_is_refused() {
    let mut sim = Sim::booted();
    let ask = sim.intent(Intent::CreateTeam { project: test_project_id(), team: team("1"), site: in_root(), draft: draft(), members: vec![] });
    assert_eq!(sim.refusal(ask), Some(Refusal::Busy));
    let ask = sim.intent(Intent::CreateProject { project: test_project_id(), name: "x".into(), worktree_base: None, folders: vec!["/x".into()] });
    assert_eq!(sim.refusal(ask), Some(Refusal::Busy));
}

#[test]
fn a_resume_plan_that_never_comes_is_refused_by_its_deadline_and_holds_no_close() {
    // The plugin's hook that builds a resume's plan hangs: nothing answers
    // the PrepareResume. Every other command is answered and every timer
    // fired — the deadline among them.
    let quiet = |sim: &mut Sim| {
        for _ in 0..200 {
            let moved = sim.round_answering(&|_| Ok(()), &|cmd| !matches!(cmd, Cmd::PrepareResume { .. }));
            let timers = sim.timers();
            for timer in timers.clone() {
                sim.send(timer);
            }
            if !moved && timers.is_empty() {
                return;
            }
        }
        panic!("the machine never went quiet");
    };
    for close in ["project", "team", "archive"] {
        let mut sim = Sim::starting(root_facts());
        let ask = sim.intent(resume_history());
        quiet(&mut sim);
        assert_eq!(sim.refusal(ask), Some(Refusal::PlanExpired));
        assert!(sim.state.ops.values().all(|op| !matches!(op.kind, Kind::Seat(_))), "it ends once its plan is dropped");
        let closing = match close {
            "project" => sim.close(Intent::CloseProject { project: test_project_id(), consent: Consent::default() }),
            "team" => sim.close(disband("1", Consent::default())),
            _ => sim.intent(Intent::Archive { project: test_project_id() }),
        };
        quiet(&mut sim);
        assert!(matches!(sim.answer(closing), Some(Answer::Accepted { .. })), "{close}: {:?}", sim.answer(closing));
    }
}

#[test]
fn a_resume_plan_that_comes_after_its_deadline_lands_nothing() {
    let mut sim = Sim::starting(root_facts());
    let ask = sim.intent(resume_history());
    let op = sim.pending_matching(|cmd| matches!(cmd, Cmd::PrepareResume { .. }))[0].id.op;
    let panes = sim.state.world.panes.len();
    sim.send(Event::Timer(Timer::Plan { op }));
    assert_eq!(sim.refusal(ask), Some(Refusal::PlanExpired));
    assert_eq!(sim.pending_matching(|cmd| matches!(cmd, Cmd::DropBuild { .. })).len(), 1);
    sim.apply(|cmd| matches!(cmd, Cmd::PrepareResume { .. }));
    assert!(sim.pending_matching(|cmd| matches!(cmd, Cmd::AddPane { .. })).is_empty());
    sim.drive();
    assert_eq!(sim.state.world.panes.len(), panes);
    assert!(sim.state.ops.is_empty(), "{:?}", sim.state.ops);
}

fn edit_request(sim: &Sim, project: ProjectId, patch: model::ProjectPatch) -> Intent {
    let project_record = &sim.state.world.projects[&project];
    let instance = sim.state.starts.facts.as_ref().unwrap().projects[&project].instance.clone();
    Intent::EditProject {
        project, page: sim.state.page, instance,
        expected: Box::new(model::ProjectSettings {
            name: project_record.name.clone(), mark: project_record.mark.clone(),
            worktree_base_dir: project_record.base.as_ref().map(|base| base.as_str().into()),
        }),
        patch: Box::new(patch),
    }
}

fn is_project_edit(cmd: &Cmd) -> bool {
    matches!(cmd, Cmd::ApplyProjectEdit { .. })
}

#[test]
fn a_project_edit_validates_the_whole_patch_before_asking_for_a_write() {
    let mut sim = Sim::starting(root_facts());
    for (name, mark, why) in [
        ("partial", "web", Refusal::MarkTooLong),
        ("  ", "w", Refusal::ProjectNameRequired),
    ] {
        let ask = sim.intent(edit_request(&sim, test_project_id(), model::ProjectPatch {
            name: Some(name.into()), mark: Some(mark.into()), ..Default::default()
        }));
        assert_eq!(sim.refusal(ask), Some(why));
    }
    let ask = sim.intent(edit_request(&sim, test_project_id(), model::ProjectPatch { name: Some(" app ".into()), ..Default::default() }));
    sim.accepted_op(ask);
    assert!(sim.pending_matching(is_project_edit).is_empty());
    assert_eq!(sim.state.world.projects[&test_project_id()].name, "app");
}

#[test]
fn a_project_edit_and_a_new_team_in_its_folder_cannot_pass_each_other() {
    let mut sim = Sim::starting(root_facts());
    let edit = edit_request(&sim, elsewhere(), model::ProjectPatch { name: Some("new".into()), ..Default::default() });
    let make = Intent::CreateTeam { project: elsewhere(), team: team("new"), site: Site::Existing { cwd: Dir::new("/b") }, draft: draft(), members: vec![] };
    for stale_page in [true, false] {
        let mut stale = edit.clone();
        if let Intent::EditProject { page, instance, .. } = &mut stale {
            if stale_page { *page += 1; } else { *instance = "replaced".into(); }
        }
        let ask = sim.intent(stale);
        assert_eq!(sim.refusal(ask), Some(Refusal::ProjectChanged));
    }
    let moving = sim.intent(edit.clone());
    let blocked = sim.intent(make.clone());
    assert_eq!(sim.refusal(blocked), Some(Refusal::Busy));
    sim.reply(is_project_edit, Outcome::Applied { revision: None });
    assert_eq!(sim.refusal(moving), Some(Refusal::ProjectChanged));
    assert_eq!(sim.state.world.projects[&elsewhere()].folders[0].path, Dir::new("/b"));
    let creating = sim.intent(make);
    assert!(sim.refusal(creating).is_none());
    let blocked = sim.intent(edit);
    assert_eq!(sim.refusal(blocked), Some(Refusal::Busy));
    assert!(sim.pending_matching(is_project_edit).is_empty());
}

fn moved_project(sim: &mut Sim, cwd: &str, repo: Option<Dir>) {
    let row = sim.state.world.projects.get_mut(&elsewhere()).unwrap();
    row.folders[0].path = Dir::new(cwd);
    row.folders[0].common = repo;
    sim.facts(|_| {});
}

#[test]
fn an_edited_project_names_roots_and_places_what_comes_after_by_its_edit() {
    let mut sim = Sim::starting(root_facts());
    let ask = sim.intent(edit_request(&sim, elsewhere(), model::ProjectPatch {
        name: Some(" web ".into()), mark: Some(" 🦀a ".into()), worktree_base_dir: Some(" /wt2 ".into()),
    }));
    sim.apply(is_project_edit);
    assert!(sim.answer(ask).is_none());
    assert_eq!(sim.state.world.projects[&elsewhere()].folders[0].path, Dir::new("/b"));
    sim.save();
    assert!(matches!(sim.answer(ask), Some(Answer::Accepted { .. })));
    let edited = &sim.state.world.projects[&elsewhere()];
    assert_eq!((edited.folders[0].path.as_str(), edited.mark.as_deref()), ("/b", Some("🦀a")));
    let (_, place) = super::queries::suggest(&sim.state, &elsewhere(), "root", 1).unwrap();
    assert!(place.path.as_str().starts_with("/wt2/") && place.path.as_str().contains("web"), "{place:?}");
    assert!(place.branch.contains("web"), "{place:?}");
    sim.intent(edit_request(&sim, elsewhere(), model::ProjectPatch {
        worktree_base_dir: Some(" ".into()), mark: Some("".into()), ..Default::default()
    }));
    sim.drive();
    assert!(sim.state.world.projects[&elsewhere()].mark.is_none());
    assert_eq!(super::queries::suggest(&sim.state, &elsewhere(), "root", 1), None);
}

// ---------------------------------------------------------------- boot

#[test]
fn a_restored_close_asks_again_under_the_same_ids_and_forgets_even_what_the_deck_still_holds() {
    let mut first = Sim::booted();
    first.close(disband("1", Consent::default()));
    first.write_journals();
    first.apply(|cmd| matches!(cmd, Cmd::Retire { .. }));
    first.write_journals();
    let entry = first.disk.values().next().cloned().expect("on disk");
    let remove_id = entry.commands.iter().find(|sent| matches!(sent.command.cmd, Cmd::RemoveTeam { .. })).map(|sent| sent.command.id);
    // The app dies here; the deck on disk still holds team-1.
    let mut sim = Sim::booted_with(deck(), vec![entry.clone()]);
    assert!(sim.state.forgotten.teams.contains(&team("1")), "forgotten from the journal");
    let removes = sim.pending_matching(|cmd| matches!(cmd, Cmd::RemoveTeam { .. }));
    assert_eq!(removes.len(), 1);
    if let Some(id) = remove_id {
        assert_eq!(removes[0].id, id, "the same exact id");
    }
    sim.drive();
    assert!(sim.disk.is_empty());
    assert!(!sim.state.world.teams.contains_key(&team("1")));
}

/// The window between an owner's answer and the deck's save: the journal
/// must not take an applied deck command for a settled one.
#[test]
fn a_deck_command_applied_but_not_saved_is_asked_again_after_a_crash() {
    let mut first = Sim::booted();
    first.close(disband("1", Consent::default()));
    for _ in 0..4 {
        first.write_journals();
        first.apply(|cmd| !matches!(cmd, Cmd::RemoveTeam { .. }));
        first.save();
    }
    first.apply(|cmd| matches!(cmd, Cmd::RemoveTeam { .. }));
    first.flush_journals();
    let entry = first.disk.values().next().cloned().expect("on disk");
    let remove = entry.commands.iter().find(|sent| matches!(sent.command.cmd, Cmd::RemoveTeam { .. })).expect("sent");
    assert!(!remove.settled, "applied, but the deck holding it is not saved yet");
    // The app dies before the save; the deck on disk still holds team-1.
    let mut sim = Sim::booted_with(deck(), vec![entry]);
    assert_eq!(sim.pending_matching(|cmd| matches!(cmd, Cmd::RemoveTeam { .. })).len(), 1, "asked again");
    sim.drive();
    assert!(!sim.state.world.teams.contains_key(&team("1")));

    // Saved, it is written settled.
    first.save();
    first.flush_journals();
    let entry = first.disk.values().next().cloned().expect("on disk");
    assert!(entry.commands.iter().any(|sent| matches!(sent.command.cmd, Cmd::RemoveTeam { .. }) && sent.settled));
}

#[test]
fn a_refused_command_comes_back_from_the_journal_refused() {
    let mut first = Sim::booted();
    first.close(disband("1", Consent::default()));
    first.write_journals();
    first.reply(|cmd| matches!(cmd, Cmd::Retire { pane, .. } if *pane == PaneId(1)), Outcome::Rejected { why: why("gone") });
    first.flush_journals();
    let entry = first.disk.values().next().cloned().expect("on disk");
    let retire = entry.commands.iter().find(|sent| matches!(sent.command.cmd, Cmd::Retire { pane, .. } if pane == PaneId(1))).expect("sent");
    assert_eq!((retire.settled, retire.rejected.as_ref()), (true, Some(&why("gone"))));
    let sim = Sim::booted_with(deck(), vec![entry]);
    let op = sim.state.ops.values().next().expect("restored");
    assert!(op.sent.iter().any(|sent| sent.rejected() == Some(&why("gone"))), "a refusal, not an application");
}

#[test]
fn an_open_fork_at_boot_is_rolled_back_by_both_discard_lists() {
    let entry = Entry {
        op: OpId(6),
        project: test_project_id(),
        work: Work::Fork {
            pane: PaneId(1),
            source: SessionKey { agent: "claude".into(), session: "s".into() },
            team: None,
            ticket: None,
            discard: Some(Discard { plugin: "claude".into(), once_started: vec!["/c/scratch".into()], if_never_started: vec!["/c/copy".into()] }),
        },
        joined: vec![],
        commands: vec![],
        done: vec![],
    };
    let mut sim = Sim::booted_with(deck(), vec![entry]);
    assert!(!sim.owed().iter().any(|e| matches!(e, Effect::Clean { op: OpId(6), .. })));
    sim.apply(changes_rows);
    sim.save();
    let discard = sim.owed().into_iter().find_map(|effect| match effect {
        Effect::Clean { how: Clean::Discard { paths, .. }, .. } => Some(paths),
        _ => None,
    });
    assert_eq!(discard, Some(vec!["/c/scratch".into(), "/c/copy".into()]), "the copy too: the fork did not finish");
    sim.drive();
    assert!(!sim.state.world.panes.contains_key(&PaneId(1)), "its pane leaves the deck");
    assert!(sim.disk.is_empty());
}

#[test]
fn a_fork_rolled_back_at_boot_never_replays_an_unconfirmed_addition() {
    let (mut pane, _, _) = forked_up_to_its_binding();
    pane.flush_journals();
    let (mut team, _, _, _) = forked_into_its_own_worktree();
    team.flush_journals();
    let addition = |cmd: &Cmd| matches!(cmd, Cmd::AddTeam { .. } | Cmd::AddPane { .. });
    for mut entry in [pane, team].map(|sim| sim.disk.into_values().next().unwrap()) {
        assert!(entry.commands.iter().any(|sent| addition(&sent.command.cmd)));
        for sent in &mut entry.commands {
            if addition(&sent.command.cmd) {
                sent.settled = false;
            }
        }
        let mut sim = Sim::booted_with(deck(), vec![entry.clone()]);
        assert!(sim.pending_matching(addition).is_empty());
        sim.drive();
        assert!(!sim.carried.iter().any(addition));
        if matches!(entry.work, Work::Fork { ticket: Some(_), .. }) {
            assert_eq!(sim.disk[&entry.op], entry);
        } else {
            assert!(sim.disk.is_empty());
        }
    }
}

/// A plan is built for the launch that asked for it. A fork whose hook was
/// asked and never answered before the launch ended is taken back at boot
/// without asking the hook again: its plan was for a run that is gone, and
/// whatever the page now holds of the conversation is another ask's.
#[test]
fn a_build_asked_in_a_launch_that_ended_is_never_asked_again() {
    let source = SessionKey { agent: "claude".into(), session: "s".into() };
    let unanswered = |index: u32, cmd: Cmd| crate::domain::journal::Sent { command: crate::domain::command::Command { id: CommandId { op: OpId(6), index }, cmd }, settled: false, rejected: None };
    let entry = Entry {
        op: OpId(6),
        project: test_project_id(),
        work: Work::Fork { pane: PaneId(1), source: source.clone(), team: None, ticket: None, discard: None },
        joined: vec![],
        commands: vec![
            unanswered(0, Cmd::Fork { project: test_project_id(), pane: PaneId(1), source: source.clone(), cwd: Dir::new("/repo"), draft: draft() }),
            unanswered(1, Cmd::PrepareResume { start: None, project: test_project_id(), pane: PaneId(1), source, draft: draft() }),
        ],
        done: vec![],
    };
    let mut sim = Sim::booted_with(deck(), vec![entry]);
    let builds = |cmd: &Cmd| matches!(cmd, Cmd::Fork { .. } | Cmd::PrepareResume { .. });
    assert_eq!(sim.pending_matching(builds), vec![], "no build is asked again");
    sim.drive();
    assert!(!sim.carried.iter().any(builds));
    assert!(!sim.state.world.panes.contains_key(&PaneId(1)), "the fork is taken back");
    assert!(sim.disk.is_empty());
}

/// A lapsed build is no build still out: a creation restored with the plan
/// of its resume lapsed owes that plan no deadline, and drops no build
/// nobody runs.
#[test]
fn a_lapsed_build_owes_no_deadline() {
    let source = SessionKey { agent: "claude".into(), session: "s".into() };
    let entry = Entry {
        op: OpId(3),
        project: test_project_id(),
        work: Work::Create {
            team: team("lost"),
            ticket: crate::domain::journal::Ticket { plan: None, birth: None, issue: None, repo: Dir::new("/repo"), path: Dir::new("/wt/kd-app-7"), branch: "kd/app/7".into(), base: None },
        },
        joined: vec![],
        commands: vec![crate::domain::journal::Sent {
            command: crate::domain::command::Command { id: CommandId { op: OpId(3), index: 0 }, cmd: Cmd::PrepareResume { start: None, project: test_project_id(), pane: PaneId(9), source, draft: draft() } },
            settled: false,
            rejected: None,
        }],
        done: vec![],
    };
    let sim = Sim::booted_with(deck(), vec![entry]);
    assert!(sim.pending_matching(|cmd| matches!(cmd, Cmd::PrepareResume { .. })).is_empty());
    assert!(!sim.timers().contains(&Event::Timer(Timer::Plan { op: OpId(3) })), "{:?}", sim.timers());
}

/// An open fork whose pane is gone from the deck, with no team of its own:
/// it knows no team it landed on — none is made up — and is taken back.
#[test]
fn an_open_fork_with_neither_pane_nor_team_knows_no_team_and_is_taken_back() {
    let entry = Entry {
        op: OpId(6),
        project: test_project_id(),
        work: Work::Fork {
            pane: PaneId(77),
            source: SessionKey { agent: "claude".into(), session: "s".into() },
            team: None,
            ticket: None,
            discard: Some(Discard { plugin: "claude".into(), once_started: vec![], if_never_started: vec!["/c/copy".into()] }),
        },
        joined: vec![],
        commands: vec![],
        done: vec![],
    };
    let mut sim = Sim::booted_with(deck(), vec![entry]);
    assert!(matches!(&sim.state.ops[&OpId(6)].kind, Kind::Fork(fork) if fork.team.is_none()), "no team made up");
    sim.drive();
    assert!(sim.disk.is_empty(), "taken back");
}

#[test]
fn a_quarantined_deck_removes_nothing_a_restored_operation_owes_and_keeps_its_entry() {
    let fork = Entry {
        op: OpId(6),
        project: test_project_id(),
        work: Work::Fork {
            pane: PaneId(1),
            source: SessionKey { agent: "claude".into(), session: "s".into() },
            team: None,
            ticket: None,
            discard: Some(Discard { plugin: "claude".into(), once_started: vec!["/c/scratch".into()], if_never_started: vec!["/c/copy".into()] }),
        },
        joined: vec![],
        commands: vec![],
        done: vec![],
    };
    let mut sim = Sim::new(vec![fork]);
    let ask = sim.next_ask();
    sim.send(Event::Handshake { ask, deck: deck(), load: Load::Quarantined , starts: None });
    for _ in 0..6 {
        sim.write_journals();
        sim.apply(|_| true);
        sim.save();
        assert!(!sim.owed().iter().any(|effect| matches!(effect, Effect::Clean { .. })), "no removal: {:?}", sim.owed());
    }
    assert!(sim.disk.contains_key(&OpId(6)), "the debt stays in the journal for a launch that reads the deck whole");
}

#[test]
fn a_quarantined_deck_holds_a_restored_close_whole_its_forgetting_included() {
    let close = Entry {
        op: OpId(7),
        project: test_project_id(),
        work: Work::Close {
            progress: Default::default(),
            target: Target::Project,
            teams: vec![team("1"), team("r")],
            panes: vec![PaneId(1), PaneId(2), PaneId(3)],
            consent: Consent { stops: vec![PaneId(1), PaneId(2), PaneId(3)], ..consent_for_team_1() },
            removals: vec![],
            space: None,
        },
        joined: vec![],
        // A launch that loaded the deck had already sent the forgetting, and
        // died before the owner carried it.
        commands: vec![crate::domain::journal::Sent {
            command: crate::domain::command::Command { id: CommandId { op: OpId(7), index: 0 }, cmd: Cmd::ForgetBoards { project: test_project_id() } },
            settled: false,
            rejected: None,
        }],
        done: vec![],
    };
    let mut sim = Sim::new(vec![close]);
    let ask = sim.next_ask();
    sim.send(Event::Handshake { ask, deck: deck(), load: Load::Quarantined , starts: None });
    sim.drive();
    let forgetting = |cmd: &Cmd| matches!(cmd, Cmd::ForgetBoards { .. } | Cmd::ForgetPaneMail { .. } | Cmd::DeleteTeamTasks { .. });
    assert!(!sim.carried.iter().any(forgetting), "no owner forgets on a quarantined deck: {:?}", sim.carried);
    assert!(!sim.pending().iter().any(|due| forgetting(&due.cmd)), "not even handed to its owner");
    assert!(sim.cleaned.is_empty(), "nothing removed: {:?}", sim.cleaned);
    assert!(sim.disk.contains_key(&OpId(7)), "the close waits whole, its entry on disk, for a launch that reads the deck");
    assert!(sim.disk[&OpId(7)].commands.iter().any(|sent| sent.command.id == CommandId { op: OpId(7), index: 0 } && !sent.settled), "kept, under its id");
}

#[test]
fn a_creation_entry_without_a_matching_result_keeps_its_place_without_replaying() {
    let entry = Entry {
        op: OpId(3),
        project: test_project_id(),
        work: Work::Create {
            team: team("lost"),
            ticket: crate::domain::journal::Ticket { plan: None, birth: None, issue: None, repo: Dir::new("/repo"), path: Dir::new("/wt/kd-app-7"), branch: "kd/app/7".into(), base: None },
        },
        joined: vec![],
        commands: vec![],
        done: vec![],
    };
    let mut sim = Sim::booted_with(deck(), vec![entry]);
    sim.drive();
    assert!(sim.state.ops[&OpId(3)].owed);
    assert!(!sim.cleaned.iter().any(|how| matches!(how, Clean::Checkout { .. } | Clean::BranchAt { .. })));
    assert!(held_in(&sim.state, &test_project_id()).holds_branch("kd/app/7"));
    let owner = LaunchOwner::Plugin { plugin: "run".into(), project: test_project_id() };
    let ask = sim.next_ask();
    sim.send(Event::Lease { ask, lease: LeaseAsk::Launch { project: test_project_id(), owner, dir: Some(Dir::new("/wt/kd-app-7")) } });
    assert_eq!(sim.answer(ask), Some(Answer::refused(Refusal::TargetLeaving)));
    assert!(matches!(lease(&mut sim, 3, "/repo"), Answer::Leased { .. }));
}

#[test]
fn a_creation_the_deck_says_was_going_on_with_no_entry_becomes_failed_with_retry() {
    let mut facts = deck();
    // Retry keeps to its ticket's repository, wherever that folder stands.
    facts.projects[0].folders.push(plain("original", "/original", None));
    facts.projects[0].teams.push(TeamFacts { common: None, id: team("p"), at: TeamAtFacts::Provisioning { repo: Some(Dir::new("/original")), base: Some("main".into()), path: Dir::new("/wt/kd-app-5"), branch: Some("kd/app/5".into()) } });
    let mut sim = Sim::booted_with(facts, Vec::new());
    sim.drive();
    assert_eq!(snapshot(&sim.state).teams[&team("p")], TeamPhase::Failed);
    assert_eq!(snapshot(&sim.state).gates[&team("p")].retry, None);
    let ask = sim.intent(Intent::Retry { project: test_project_id(), team: team("p") });
    applied_unsaved(&mut sim);
    assert!(sim.owed().iter().any(|e| matches!(e, Effect::CreateWorktree { ticket, .. }
        if ticket.repo == Dir::new("/original") && ticket.base.as_deref() == Some("main"))));
    sim.drive();
    assert!(matches!(sim.answer(ask), Some(Answer::Accepted { .. })));
    assert_eq!(snapshot(&sim.state).teams[&team("p")], TeamPhase::Live);
}

#[test]
fn boot_reconciles_the_stores_tasks_and_mail_of_what_the_deck_no_longer_holds() {
    let mut sim = Sim::booted_with(deck(), Vec::new());
    let teams = sim.pending_matching(|cmd| matches!(cmd, Cmd::RetainTeams { .. }));
    assert!(teams.is_empty());
    let retain = sim.owed().into_iter().find_map(|effect| match effect {
        Effect::Clean { how: Clean::Retain { projects }, .. } => Some(projects),
        _ => None,
    });
    assert_eq!(retain, Some(vec![test_project_id()]));
    sim.drive();
    assert!(sim.state.ops.is_empty());
}

/// Stores that would not let go of what the deck no longer holds are said,
/// with their reason; the next launch tries again.
#[test]
fn boot_says_when_the_stores_kept_what_the_deck_no_longer_holds() {
    let mut sim = Sim::booted_with(deck(), Vec::new());
    sim.drive_with(&failing(|how| matches!(how, Clean::Retain { .. })));
    let warnings = sim.warnings();
    assert!(warnings.iter().any(|warning| matches!(warning, Warning::StoresKept { reason, .. } if reason == "refused")), "{warnings:?}");
}

/// Crash after the deck saved the result but before the journal caught up.
/// A different result on the same team must never be overwritten.
#[test]
fn a_restored_creation_accepts_only_its_saved_result_without_recreating_it() {
    let path = Dir::new("/wt/kd-app-1");
    let ticket = Ticket { plan: None, birth: None, issue: None, repo: Dir::new("/repo"), path: path.clone(), branch: "kd/app/1".into(), base: None };
    let cmd = Cmd::SettleTeam { project: test_project_id(), team: team("1"), cwd: path, branch: Some(ticket.branch.clone()), source: None };
    let entry = Entry {
        op: OpId(5), project: test_project_id(), work: Work::Create { team: team("1"), ticket },
        joined: vec![], done: vec![],
        commands: vec![crate::domain::journal::Sent {
            command: Command { id: CommandId { op: OpId(5), index: 0 }, cmd }, settled: false, rejected: None,
        }],
    };
    let mut sim = Sim::booted_with(deck(), vec![entry.clone()]);
    assert!(!sim.owed().iter().any(|e| matches!(e, Effect::CreateWorktree { .. })));
    sim.drive();
    assert!(sim.disk.is_empty());
    assert!(!sim.carried.iter().any(|c| matches!(c, Cmd::SettleTeam { .. })));

    let mut facts = deck();
    facts.projects[0].teams[0].at = TeamAtFacts::Attached { cwd: Dir::new("/elsewhere"), branch: None };
    let mut sim = Sim::booted_with(facts, vec![entry.clone()]);
    sim.drive();
    assert_eq!(sim.disk[&entry.op], entry);
    assert_eq!(sim.state.world.team_cwd(&team("1")), Some(Dir::new("/elsewhere")));
    assert_eq!(snapshot(&sim.state).teams[&team("1")], TeamPhase::Owed);
    assert!(!sim.carried.iter().any(|c| matches!(c, Cmd::SettleTeam { .. })));
}

#[test]
fn an_interrupted_creation_verifies_its_receipt_before_settling_without_another_add() {
    let mut sim = Sim::booted();
    sim.intent(Intent::CreateTeam { project: test_project_id(), team: team("n"), site: Site::New { place: None, base: None, source: from_root() }, draft: draft(), members: vec![] });
    applied_unsaved(&mut sim);
    sim.save();
    sim.flush_journals();
    let TeamAt::Creating { op, ticket } = sim.state.world.teams[&team("n")].at.clone() else { panic!("creating") };
    let mut facts = deck();
    facts.projects[0].teams.push(TeamFacts { common: None, id: team("n"), at: TeamAtFacts::Provisioning {
        repo: Some(ticket.repo.clone()), path: ticket.path.clone(), branch: Some(ticket.branch.clone()), base: ticket.base.clone(),
    }});
    let before = sim.disk[&op].clone();
    sim.send(Event::Created { op, result: Ok(birth()) });
    sim.flush_journals();
    let receipt = sim.state.receipts.last().unwrap().clone();
    let reboot = |entry: Entry, proof| {
        let mut next = Sim::new(vec![entry]);
        next.state.receipts.push(proof);
        next.send(Event::Handshake { ask: AskId(1), deck: facts.clone(), load: Load::Loaded, starts: None });
        assert!(next.pending().iter().all(|c| !matches!(c.cmd, Cmd::SettleTeam { .. } | Cmd::AddTeam { .. })));
        assert!(!next.owed().iter().any(|e| matches!(e, Effect::CreateWorktree { .. })));
        next
    };
    let mut other = receipt.clone();
    other.ticket.plan.as_mut().unwrap().attempt.push('x');
    let mut held = reboot(before.clone(), other);
    held.drive();
    assert_eq!(snapshot(&held.state).teams[&team("n")], TeamPhase::Owed);
    let mut changed = reboot(before.clone(), receipt.clone());
    changed.send(Event::Verified { op, result: Err("changed".into()) });
    changed.drive();
    assert_eq!(snapshot(&changed.state).teams[&team("n")], TeamPhase::Owed);
    for entry in [before, sim.disk[&op].clone()] {
        let mut next = reboot(entry, receipt.clone());
        assert!(next.owed().iter().any(|e| matches!(e, Effect::VerifyCreated { ticket, .. } if **ticket == receipt.ticket)));
        next.send(Event::Verified { op, result: Ok(()) });
        next.drive();
        assert_eq!(next.carried.iter().filter(|cmd| matches!(cmd, Cmd::SettleTeam { .. })).count(), 1);
        assert!(next.disk.is_empty());
    }
}

#[test]
fn a_saved_pre_git_refusal_releases_retry_only_for_the_same_request() {
    let path = Dir::new("/wt/new");
    let op = OpId(5);
    let Event::Probed { result: Ok(plan), .. } = planned(op, path.clone(), false) else { unreachable!() };
    let ticket = Ticket { plan: Some(plan), birth: None, issue: None, repo: Dir::new("/repo"), path, branch: "review".into(), base: None };
    let mut facts = deck();
    facts.projects[0].teams.push(TeamFacts { common: None, id: team("n"), at: TeamAtFacts::Provisioning {
        repo: Some(ticket.repo.clone()), path: ticket.path.clone(), branch: Some(ticket.branch.clone()), base: None,
    }});
    let entry = Entry {
        op, project: test_project_id(), work: Work::Create { team: team("n"), ticket: ticket.clone() },
        joined: vec![], done: vec![],
        commands: vec![crate::domain::journal::Sent {
            command: Command { id: CommandId { op, index: 0 }, cmd: Cmd::FailTeam { project: test_project_id(), team: team("n"), reason: "refused".into() } },
            settled: true, rejected: None,
        }],
    };
    let retry = || Intent::Retry { project: test_project_id(), team: team("n") };
    let mut legacy = entry.clone();
    if let Work::Create { ticket, .. } = &mut legacy.work { ticket.plan = None; }
    for saved in [entry.clone(), legacy] {
        let mut sim = Sim::booted_with(facts.clone(), vec![saved]);
        sim.drive();
        assert!(sim.disk.is_empty());
        assert_eq!(snapshot(&sim.state).teams[&team("n")], TeamPhase::Failed);
        let ask = sim.intent(retry());
        sim.drive();
        assert!(matches!(sim.answer(ask), Some(Answer::Accepted { .. })));
    }
    let mut wrong_op = entry.clone();
    wrong_op.commands[0].command.id.op = OpId(6);
    let mut other = entry.clone();
    if let Work::Create { ticket, .. } = &mut other.work { ticket.repo = Dir::new("/other"); }
    let mut uncertain = entry;
    if let Work::Create { ticket, .. } = &mut uncertain.work { ticket.issue = Some(crate::domain::journal::CreationIssue::Add); }
    for saved in [wrong_op, other, uncertain] {
        let mut sim = Sim::booted_with(facts.clone(), vec![saved.clone()]);
        sim.drive();
        assert_eq!(snapshot(&sim.state).teams[&team("n")], TeamPhase::Owed);
        let ask = sim.intent(retry());
        assert!(sim.refusal(ask).is_some());
        assert_eq!(sim.disk[&op], saved);
        assert!(!sim.owed().iter().any(|e| matches!(e, Effect::CreateWorktree { .. })));
    }
}

/// A step of a fork's rollback that fails is said, with its reason.
#[test]
fn a_forks_rollback_step_that_fails_is_said() {
    let (mut sim, op, _ticket) = a_worktree_fork_with_a_hung_hook();
    sim.send(Event::HookEnded { op });
    sim.drive_with(&failing(|how| matches!(how, Clean::Checkout { .. })));
    let warnings = sim.warnings();
    assert!(
        warnings.iter().any(|warning| matches!(warning, Warning::StepFailed { op: failed, step: Step::Checkout { .. }, reason } if *failed == op && reason == "refused")),
        "{warnings:?}"
    );
}

/// The guard of a creation whose project is gone. The capture queues a
/// project's close behind the additions begun before it, so no ordinary
/// run of events gets here; the test takes the project's row away by hand
/// to stand for one that did. Such a creation adds nothing: it is said, and
/// the operation is refused and owed.
#[test]
fn a_creation_whose_project_went_before_its_answer_is_said_and_owed() {
    let mut sim = Sim::starting(root_facts());
    let ask = sim.intent(Intent::CreateTeam { project: test_project_id(), team: team("n"), site: sim.checked_main("root", true), draft: draft(), members: vec![] });
    sim.write_journals();
    let op = *sim.state.ops.keys().next().expect("the creation");
    sim.apply(|cmd| matches!(cmd, Cmd::AddTeam { .. }));
    sim.state.world.projects.remove(&test_project_id());
    sim.save();
    assert!(sim.warnings().contains(&Warning::ProjectGone { op }), "{:?}", sim.warnings());
    assert_eq!(sim.refusal(ask), Some(Refusal::NotFound));
    assert!(sim.state.ops[&op].owed, "neither running on nor ending");
}

// ---------------------------------------------------------------- the fork

fn fork_into(name: &str) -> Intent {
    Intent::Continue {
        project: test_project_id(),
        landing: Landing::Team { team: team(name) },
        source: SessionKey { agent: "claude".into(), session: "s1".into() },
        how: Continuation::Fork,
        member: draft(),
    }
}

/// Run a fork into team-r up to its hook call.
fn forking() -> (Sim, AskId, OpId) {
    let mut sim = Sim::booted();
    let ask = sim.intent(fork_into("r"));
    sim.write_journals();
    let op = *sim.state.ops.keys().next().unwrap();
    assert_eq!(sim.pending_matching(|cmd| matches!(cmd, Cmd::Fork { .. })).len(), 1, "the hook is called after the entry is on disk");
    (sim, ask, op)
}

/// Run a fork into team-r up to its binding: its hook answered and ended,
/// its pane added and saved. Its op and its pane.
fn forked_up_to_its_binding() -> (Sim, OpId, PaneId) {
    let (mut sim, ask, op) = forking();
    sim.apply(|cmd| matches!(cmd, Cmd::Fork { .. }));
    sim.send(Event::HookEnded { op });
    sim.flush_journals();
    sim.apply(|cmd| matches!(cmd, Cmd::AddPane { .. }));
    sim.save();
    let Some(Answer::Accepted { minted, .. }) = sim.answer(ask) else { panic!("{:?}", sim.answer(ask)) };
    (sim, op, minted.panes[0])
}

#[test]
fn a_fork_is_finished_only_once_its_launch_is_bound() {
    let (mut sim, ask, op) = forking();
    sim.apply(|cmd| matches!(cmd, Cmd::Fork { .. }));
    sim.send(Event::HookEnded { op });
    assert!(sim.pending_matching(|cmd| matches!(cmd, Cmd::AddPane { .. })).is_empty(), "not before the discard lists are on disk");
    sim.flush_journals();
    sim.apply(|cmd| matches!(cmd, Cmd::AddPane { .. }));
    sim.save();
    assert!(matches!(sim.answer(ask), Some(Answer::Accepted { .. })));
    assert_eq!(sim.pending_matching(|cmd| matches!(cmd, Cmd::ReportBinding { .. })).len(), 1);
    assert!(sim.disk.contains_key(&op), "open until the binding");
    sim.apply(|cmd| matches!(cmd, Cmd::ReportBinding { .. }));
    let discard = sim.owed().into_iter().find_map(|effect| match effect {
        Effect::Clean { how: Clean::Discard { paths, .. }, .. } => Some(paths),
        _ => None,
    });
    assert_eq!(discard, Some(vec!["/c/scratch".to_string()]), "only the once-started scaffolding");
    sim.drive();
    assert!(sim.disk.is_empty());
    assert!(sim.state.world.panes.values().any(|pane| pane.team == team("r")));
}

#[test]
fn a_fork_whose_session_ends_before_the_binding_is_rolled_back_whole() {
    let (mut sim, _, pane) = forked_up_to_its_binding();
    let session = sim.appear(LaunchOwner::Pane { pane }, None, Some("/repo"));
    sim.send(Event::SessionEnded { session });
    assert!(!sim.owed().iter().any(|e| matches!(e, Effect::Clean { .. })));
    sim.apply(changes_rows);
    sim.save();
    let discard = sim.owed().into_iter().find_map(|effect| match effect {
        Effect::Clean { how: Clean::Discard { paths, .. }, .. } => Some(paths),
        _ => None,
    });
    assert_eq!(discard, Some(vec!["/c/scratch".to_string(), "/c/copy".to_string()]));
    // A late binding is answered, and changes nothing.
    sim.apply(|cmd| matches!(cmd, Cmd::ReportBinding { .. }));
    sim.drive();
    assert!(!sim.state.world.panes.contains_key(&pane), "its pane leaves the deck");
    assert!(sim.state.forgotten.panes.contains(&pane));
}

/// How many times the page was told to retire `pane`.
fn retired(sim: &Sim, pane: PaneId) -> usize {
    sim.carried.iter().filter(|cmd| matches!(cmd, Cmd::Retire { pane: retired, .. } if *retired == pane)).count()
}

/// A fork turned back retires its pane exactly when its hook was called —
/// the hook built a plan, whether or not the pane got its rows — so what
/// the page holds of the pane ends with the fork, and the fork ends only
/// once the page has done it.
#[test]
fn a_fork_turned_back_retires_its_pane_exactly_when_its_hook_was_called() {
    // Its pane added, then its session ending before the binding.
    let (mut sim, _, pane) = forked_up_to_its_binding();
    let session = sim.appear(LaunchOwner::Pane { pane }, None, Some("/repo"));
    sim.send(Event::SessionEnded { session });
    sim.apply(|cmd| matches!(cmd, Cmd::ReportBinding { .. }));
    sim.drive();
    assert!(sim.disk.is_empty(), "the fork has ended");
    assert_eq!(retired(&sim, pane), 1, "added, then turned back");

    // Its add refused: no rows to remove, a plan all the same.
    let (sim, pane) = a_fork_whose_add_was_refused();
    assert_eq!(retired(&sim, pane), 1, "its add refused");

    // Restored at boot: no hook of this launch was called, nothing was
    // built in it.
    let sim = a_fork_restored_at_boot();
    assert_eq!(retired(&sim, PaneId(1)), 0, "restored at boot");

    // Its hook past its deadline: not while the call still runs — a build
    // still running would put the plan back — and once it has ended.
    let (mut sim, _, op) = forking();
    let pane = fork_pane(&sim, op);
    sim.send(Event::Timer(Timer::Fork { op }));
    sim.apply(|cmd| matches!(cmd, Cmd::DropBuild { .. } | Cmd::Fork { .. }));
    assert!(sim.pending_matching(|cmd| matches!(cmd, Cmd::Retire { .. })).is_empty(), "the hook's call still runs");
    sim.send(Event::HookEnded { op });
    sim.drive();
    assert!(sim.state.ops.is_empty(), "the fork has ended");
    assert_eq!(retired(&sim, pane), 1, "its hook past its deadline");
}

/// A fork into team-r whose add the deck refused, run to its end: its
/// hook was called, its pane got no rows. Its pane.
fn a_fork_whose_add_was_refused() -> (Sim, PaneId) {
    let (mut sim, ask, op) = forking();
    let pane = fork_pane(&sim, op);
    sim.apply(|cmd| matches!(cmd, Cmd::Fork { .. }));
    sim.send(Event::HookEnded { op });
    sim.flush_journals();
    sim.reply(|cmd| matches!(cmd, Cmd::AddPane { .. }), Outcome::Rejected { why: why("role") });
    assert!(matches!(sim.answer(ask), Some(Answer::Refused { .. })));
    sim.drive();
    assert!(sim.disk.is_empty(), "the fork has ended");
    (sim, pane)
}

/// A fork onto pane 1, open in the journal at boot, run to its end: its
/// pane is on the deck, and no hook of this launch was called for it.
fn a_fork_restored_at_boot() -> Sim {
    let entry = Entry {
        op: OpId(6),
        project: test_project_id(),
        work: Work::Fork {
            pane: PaneId(1),
            source: SessionKey { agent: "claude".into(), session: "s".into() },
            team: None,
            ticket: None,
            discard: None,
        },
        joined: vec![],
        commands: vec![],
        done: vec![],
    };
    let mut sim = Sim::booted_with(deck(), vec![entry]);
    sim.drive();
    assert!(sim.disk.is_empty(), "the fork has ended");
    sim
}

/// A fork turned back lets go of the pane whose rows it removes — the slot
/// its process held — as a stop does: once nothing of its launch runs, not
/// while a launch of the pane is admitted or its session lives; once; never
/// in place, for the pane leaves. The fork ends only once the page has let
/// go. A pane that never launched is let go of at once.
#[test]
fn a_fork_turned_back_lets_go_of_its_pane_once_nothing_of_its_launch_runs() {
    let refuse_binding = |sim: &mut Sim| sim.reply(|cmd| matches!(cmd, Cmd::ReportBinding { .. }), Outcome::Rejected { why: why("unbound") });
    let pending = |sim: &Sim| -> Vec<Cmd> { sim.pending().into_iter().map(|due| due.cmd).collect() };
    let due = |sim: &Sim| -> Vec<Cmd> { pending(sim).into_iter().filter(|cmd| matches!(cmd, Cmd::Release { .. })).collect() };
    let release = |pane| Cmd::Release { project: test_project_id(), pane, in_place: false, expected_open: None };

    // Its launch admitted, then its binding refused.
    let (mut sim, op, pane) = forked_up_to_its_binding();
    let Answer::Leased { permit } = lease(&mut sim, pane.0, "/repo") else { panic!("not leased") };
    let Answer::Admitted { attempt } = admit(&mut sim, permit, pane.0, "/repo") else { panic!("not admitted") };
    refuse_binding(&mut sim);
    assert!(matches!(&sim.state.ops[&op].kind, Kind::Fork(fork) if fork.stage == ForkStage::Undoing), "turned back");
    assert_eq!(due(&sim), vec![], "not while a launch of its pane is admitted");
    let session = sim.appear(LaunchOwner::Pane { pane }, Some(attempt), Some("/repo"));
    assert_eq!(due(&sim), vec![], "not while its session lives");
    sim.send(Event::SessionEnded { session });
    assert!(due(&sim).is_empty());
    sim.apply(changes_rows);
    sim.save();
    assert_eq!(due(&sim), vec![release(pane)]);
    sim.drive_leaving(&|cmd| matches!(cmd, Cmd::Release { .. }));
    assert!(sim.state.ops.contains_key(&op), "it waits for the page to let go");
    assert_eq!(pending(&sim), vec![release(pane)], "and for nothing else");
    sim.drive();
    assert!(sim.state.ops.is_empty(), "and ends once it has: {:?}", sim.state.ops);
    assert_eq!(released(&sim), vec![(pane, false)], "once");

    // Never launched: nothing of its launch to wait for.
    let (mut sim, op, pane) = forked_up_to_its_binding();
    refuse_binding(&mut sim);
    assert!(due(&sim).is_empty());
    sim.apply(changes_rows);
    sim.save();
    assert_eq!(due(&sim), vec![release(pane)]);
    sim.drive();
    assert!(!sim.state.ops.contains_key(&op), "the fork has ended");
    assert_eq!(released(&sim), vec![(pane, false)], "once");

    // On a team made for it at the root, no checkout: its rows go with that
    // team, its slot all the same.
    let (mut sim, op, pane, _) = forked_onto_a_team_of_its_own(in_root());
    refuse_binding(&mut sim);
    assert!(due(&sim).is_empty());
    sim.apply(changes_rows);
    sim.save();
    assert_eq!(due(&sim), vec![release(pane)]);
    sim.drive();
    assert!(!sim.state.ops.contains_key(&op), "the fork has ended");
    assert!(sim.carried.contains(&Cmd::RemoveTeam { project: test_project_id(), team: team("f") }), "its team goes: {:?}", sim.carried);
    assert_eq!(released(&sim), vec![(pane, false)], "once");
}

/// A team a fork makes is the fork's until the fork is bound — taken back
/// whole if the fork is — so it takes nobody else meanwhile: a seat and a
/// fork onto it are refused as busy, and the snapshot's gate says so. Once
/// the fork is bound, the team takes members as any other.
#[test]
fn a_fork_s_own_team_takes_nobody_else_until_the_fork_is_bound() {
    let (mut sim, _, _, _) = forked_onto_a_team_of_its_own(in_root());
    assert_eq!(snapshot(&sim.state).gates[&team("f")].add_member, Some(Refusal::Busy));
    let seated = sim.intent(seat("f"));
    assert_eq!(sim.refusal(seated), Some(Refusal::Busy), "a seat");
    let forked = sim.intent(Intent::Continue {
        project: test_project_id(),
        landing: Landing::Team { team: team("f") },
        source: SessionKey { agent: "claude".into(), session: "s2".into() },
        how: Continuation::Fork,
        member: draft(),
    });
    assert_eq!(sim.refusal(forked), Some(Refusal::Busy), "a fork onto it");

    sim.reply(|cmd| matches!(cmd, Cmd::ReportBinding { .. }), Outcome::Applied { revision: None });
    assert_eq!(snapshot(&sim.state).gates[&team("f")].add_member, None, "bound");
    let seated = sim.intent(seat("f"));
    sim.apply(|cmd| matches!(cmd, Cmd::AddPane { .. }));
    assert!(matches!(sim.answer(seated), Some(Answer::Accepted { .. })), "a seat once it is bound: {:?}", sim.answer(seated));
}

/// A fork turned back lets go only of a pane it removes in this launch: one
/// whose add was refused never had rows, so the page never leased it, and
/// one restored at boot was a past launch's — nothing in this one holds it.
#[test]
fn a_fork_turned_back_lets_go_only_of_a_pane_it_removed_in_this_launch() {
    let (sim, _) = a_fork_whose_add_was_refused();
    assert_eq!(released(&sim), vec![], "its add refused");

    let sim = a_fork_restored_at_boot();
    assert!(sim.carried.contains(&Cmd::RemovePane { project: test_project_id(), pane: PaneId(1) }), "its rows go: {:?}", sim.carried);
    assert_eq!(released(&sim), vec![], "restored at boot");
}

/// A fork restored at boot from a build that let others land on the team
/// made for it, before it was bound. Its team standing in its folder with
/// one of them — team-1, pane 2 — the team is theirs: the fork takes back
/// its own pane's rows only, if they are on the deck, and neither the team,
/// its checkout nor its branch. A provisioning team without proof of which
/// checkout was made stays held with its ticket.
#[test]
fn a_fork_restored_at_boot_takes_its_team_only_while_the_team_is_the_fork_s() {
    let restored = |facts: DeckFacts, pane: u64, team_of: &str, path: &str| {
        let ticket = Ticket { plan: None, birth: None, issue: None, repo: Dir::new("/repo"), path: Dir::new(path), branch: "kd/app/f".into(), base: None };
        let entry = Entry {
            op: OpId(6),
            project: test_project_id(),
            work: Work::Fork {
                pane: PaneId(pane),
                source: SessionKey { agent: "claude".into(), session: "s".into() },
                team: Some(team(team_of)),
                ticket: Some(ticket),
                discard: None,
            },
            joined: vec![],
            commands: vec![],
            done: vec![],
        };
        let mut sim = Sim::booted_with(facts, vec![entry]);
        sim.drive();
        sim
    };
    let kept_its_folder = |sim: &Sim| !sim.cleaned.iter().any(|clean| matches!(clean, Clean::Checkout { .. } | Clean::BranchAt { .. }));
    let member = PaneId(2);

    let sim = restored(deck(), 1, "1", "/wt/kd-app-1");
    assert!(sim.disk.is_empty(), "the shared team is no longer the fork’s");
    assert!(sim.carried.contains(&Cmd::RemovePane { project: test_project_id(), pane: PaneId(1) }), "its own rows go: {:?}", sim.carried);
    assert!(!sim.carried.iter().any(|cmd| matches!(cmd, Cmd::RemoveTeam { .. })), "not the team's: {:?}", sim.carried);
    assert!(sim.state.world.panes.contains_key(&member) && !sim.state.forgotten.panes.contains(&member), "the member stays");
    assert!(sim.state.world.teams.contains_key(&team("1")) && !sim.state.forgotten.teams.contains(&team("1")), "and its team");
    assert!(kept_its_folder(&sim), "with its checkout and its branch: {:?}", sim.cleaned);

    let sim = restored(deck(), 9, "1", "/wt/kd-app-1");
    assert!(!sim.carried.iter().any(|cmd| matches!(cmd, Cmd::RemoveTeam { .. } | Cmd::RemovePane { .. })), "no rows go: {:?}", sim.carried);
    assert!(sim.state.world.panes.contains_key(&member) && sim.state.world.teams.contains_key(&team("1")), "the member and its team stay");
    assert!(kept_its_folder(&sim), "with its checkout and its branch: {:?}", sim.cleaned);

    let mut facts = deck();
    facts.projects[0].teams.push(TeamFacts { common: None, id: team("p"), at: TeamAtFacts::Provisioning { repo: Some(Dir::new("/repo")), base: None, path: Dir::new("/wt/kd-app-5"), branch: Some("kd/app/f".into()) } });
    facts.projects[0].panes.extend([pane_facts(4, "p"), pane_facts(5, "p")]);
    for own_pane_present in [true, false] {
        if !own_pane_present {
            facts.projects[0].panes.retain(|pane| pane.id != PaneId(4));
        }
        let sim = restored(facts.clone(), 4, "p", "/wt/kd-app-5");
        assert!(sim.disk.contains_key(&OpId(6)) && sim.state.ops[&OpId(6)].owed);
        assert!(sim.state.world.panes.contains_key(&PaneId(5)) && sim.state.world.teams.contains_key(&team("p")));
        assert!(kept_its_folder(&sim));
    }
}

/// A fork restored at boot with its team theirs now asks nothing more of the
/// team, nor of a pane but its own, that a build before this one journaled
/// while it took the team for the fork's: each lapses under its id, through
/// one more crash too. What it asked of its own pane is asked again.
#[test]
fn a_fork_restored_with_a_team_no_longer_its_own_asks_nothing_more_of_it() {
    let journaled = |index: u32, cmd: Cmd| crate::domain::journal::Sent {
        command: crate::domain::command::Command { id: CommandId { op: OpId(6), index }, cmd },
        settled: false,
        rejected: None,
    };
    let entry = Entry {
        op: OpId(6),
        project: test_project_id(),
        work: Work::Fork {
            pane: PaneId(1),
            source: SessionKey { agent: "claude".into(), session: "s".into() },
            team: Some(team("1")),
            ticket: Some(Ticket { plan: None, birth: None, issue: None, repo: Dir::new("/repo"), path: Dir::new("/wt/kd-app-1"), branch: "kd/app/f".into(), base: None }),
            discard: None,
        },
        joined: vec![],
        commands: vec![
            journaled(0, Cmd::SettleTeam { project: test_project_id(), team: team("1"), cwd: Dir::new("/wt/kd-app-1"), branch: Some("kd/app/f".into()), source: None }),
            journaled(1, Cmd::Retire { project: test_project_id(), pane: PaneId(1), expected_open: None }),
            journaled(2, Cmd::RemoveTeam { project: test_project_id(), team: team("1") }),
            journaled(3, Cmd::Retire { project: test_project_id(), pane: PaneId(2), expected_open: None }),
            journaled(4, Cmd::Release { project: test_project_id(), pane: PaneId(2), in_place: false, expected_open: None }),
        ],
        done: vec![],
    };
    let asked = |sim: &Sim| sim.pending().into_iter().map(|due| (due.id.index, due.cmd)).collect::<Vec<_>>();
    let theirs = |cmd: &Cmd| match cmd {
        Cmd::SettleTeam { .. } | Cmd::RemoveTeam { .. } => true,
        Cmd::Retire { pane, .. } | Cmd::Release { pane, .. } => *pane == PaneId(2),
        _ => false,
    };

    let mut sim = Sim::booted_with(deck(), vec![entry]);
    let first = asked(&sim);
    assert!(!first.iter().any(|(_, cmd)| theirs(cmd)), "{first:?}");
    assert!(first.contains(&(1, Cmd::Retire { project: test_project_id(), pane: PaneId(1), expected_open: None })), "its own pane's, under its id: {first:?}");
    // The launch dies with nothing answered; the next reads what it wrote.
    sim.flush_journals();
    let mut sim = Sim::booted_with(deck(), sim.disk.values().cloned().collect());
    assert_eq!(asked(&sim), first, "the same, under the same ids");

    sim.drive();
    assert!(sim.disk.is_empty(), "the fork has ended");
    assert!(!sim.carried.iter().any(theirs), "{:?}", sim.carried);
    assert!(sim.carried.contains(&Cmd::RemovePane { project: test_project_id(), pane: PaneId(1) }), "its own rows go: {:?}", sim.carried);
    assert!(sim.state.world.panes.contains_key(&PaneId(2)) && sim.state.world.teams.contains_key(&team("1")), "the member and its team stay");
}

#[test]
fn a_fork_hook_past_its_deadline_drops_the_build_and_holds_the_rollback_until_the_call_ends() {
    let (mut sim, ask, op) = forking();
    assert!(sim.timers().contains(&Event::Timer(Timer::Fork { op })));
    sim.send(Event::Timer(Timer::Fork { op }));
    assert_eq!(sim.refusal(ask), Some(Refusal::ForkStepExpired));
    assert_eq!(sim.pending_matching(|cmd| matches!(cmd, Cmd::DropBuild { .. })).len(), 1);
    // A late success: the plan is not taken.
    sim.apply(|cmd| matches!(cmd, Cmd::Fork { .. }));
    assert!(sim.pending_matching(|cmd| matches!(cmd, Cmd::AddPane { .. })).is_empty());
    assert!(sim.state.ops.contains_key(&op), "held until the hook really ended");
    sim.send(Event::HookEnded { op });
    sim.drive();
    assert!(sim.state.ops.is_empty());
    // What the late hook made is still taken back — both lists, as for any
    // fork that did not finish.
    assert!(
        sim.cleaned.contains(&Clean::Discard { plugin: "claude".into(), paths: vec!["/c/scratch".into(), "/c/copy".into()] }),
        "the late result's scaffolding: {:?}",
        sim.cleaned
    );
}

/// A fork into a team made for it, in a worktree of its own, run up to its
/// binding: its op, its pane and its checkout.
fn forked_into_its_own_worktree() -> (Sim, OpId, PaneId, Dir) {
    let (sim, op, pane, checkout) = forked_onto_a_team_of_its_own(Site::New { place: None, base: None, source: from_root() });
    (sim, op, pane, checkout.expect("the fork's worktree"))
}

/// A fork onto team-f, made for it on `site`, run up to its binding: its
/// op, its pane and the checkout made for it, if one was.
fn forked_onto_a_team_of_its_own(site: Site) -> (Sim, OpId, PaneId, Option<Dir>) {
    let mut sim = Sim::booted();
    let ask = sim.intent(Intent::Continue {
        project: test_project_id(),
        landing: Landing::NewTeam { team: team("f"), site, draft: draft() },
        source: SessionKey { agent: "claude".into(), session: "s1".into() },
        how: Continuation::Fork,
        member: draft(),
    });
    let mut checkout = None;
    for _ in 0..12 {
        sim.write_journals();
        for effect in sim.owed() {
            match effect {
                Effect::Probe { op, path, .. } => sim.send(planned(op, path, false)),
                Effect::CreateWorktree { op, ticket, .. } => {
                    checkout = Some(ticket.path.clone());
                    sim.send(Event::Created { op, result: Ok(birth()) });
                }
                _ => {}
            }
        }
        // The hook's call ends with its answer.
        let hooked = !sim.pending_matching(|cmd| matches!(cmd, Cmd::Fork { .. })).is_empty();
        sim.apply(|cmd| !matches!(cmd, Cmd::ReportBinding { .. }));
        if hooked {
            let op = *sim.state.ops.keys().next().unwrap();
            sim.send(Event::HookEnded { op });
        }
        sim.save();
    }
    let op = *sim.state.ops.keys().next().unwrap();
    let Some(Answer::Accepted { minted, .. }) = sim.answer(ask) else { panic!("{:?}", sim.answer(ask)) };
    assert!(matches!(&sim.state.ops[&op].kind, Kind::Fork(fork) if fork.stage == ForkStage::Binding), "{:#?}", sim.state.ops[&op]);
    (sim, op, minted.panes[0], checkout)
}

#[test]
fn a_restart_cannot_take_over_an_unbound_fork_without_a_running_pane() {
    let (mut sim, op, pane) = forked_up_to_its_binding();

    let restart = sim.intent(Intent::Restart { project: test_project_id(), target: stale_restart(), pane, mode: RestartMode::Resume });
    sim.drive_leaving(&|cmd| matches!(cmd, Cmd::ReportBinding { .. }));
    assert_eq!(sim.refusal(restart), Some(Refusal::Busy));
    assert!(released(&sim).is_empty());
    assert!(sim.state.ops.values().all(|op| op.teardown().is_none()), "the restart is over");
    assert!(matches!(&sim.state.ops[&op].kind, Kind::Fork(fork) if fork.stage == ForkStage::Binding));

    // The original launch finishes the fork.
    sim.drive();
    assert!(sim.state.ops.is_empty(), "{:#?}", sim.state.ops);
    assert!(sim.state.world.panes.contains_key(&pane));
}

#[test]
fn a_refused_fork_removal_keeps_its_checkout_and_plan_until_a_saved_retry() {
    let (mut sim, op, pane, _) = forked_into_its_own_worktree();
    let before = sim.cleaned.clone();
    sim.reply(|cmd| matches!(cmd, Cmd::ReportBinding { .. }), Outcome::Rejected { why: why("unbound") });
    sim.drive_leaving(&changes_rows);
    sim.reply(changes_rows, Outcome::Rejected { why: why("failed") });
    sim.drive();
    assert!(sim.disk.contains_key(&op) && sim.state.world.panes.contains_key(&pane));
    assert!(released(&sim).is_empty());
    assert_eq!(sim.cleaned, before);
    let retry = sim.timers().into_iter().find(|timer| matches!(timer, Event::Timer(Timer::RetryDeck { .. }))).unwrap();
    sim.send(retry);
    sim.apply(changes_rows);
    assert!(!sim.owed().iter().any(|e| matches!(e, Effect::Clean { .. })));
    assert!(sim.pending_matching(|cmd| matches!(cmd, Cmd::Release { .. })).is_empty());
    sim.drive();
    assert!(sim.cleaned.iter().any(|how| matches!(how, Clean::Checkout { .. })));
    assert_eq!(released(&sim), vec![(pane, false)]);
    assert!(!sim.disk.contains_key(&op));
}

/// A fork into a worktree of its own that did not finish takes back all it
/// made, as a creation would: the checkout, then the branch born with it.
#[test]
fn a_fork_taken_back_removes_its_checkout_and_then_its_branch() {
    let (mut sim, _op, pane, checkout) = forked_into_its_own_worktree();
    let session = sim.appear(LaunchOwner::Pane { pane }, None, Some(checkout.as_str()));
    sim.send(Event::SessionEnded { session });
    sim.drive_leaving(&|cmd| matches!(cmd, Cmd::ReportBinding { .. }));
    let at = |wanted: &dyn Fn(&Clean) -> bool| sim.cleaned.iter().position(wanted);
    let removed = at(&|clean| matches!(clean, Clean::Checkout { ticket, .. } if ticket.path == checkout)).expect("the checkout goes");
    let branch = at(&|clean| matches!(clean, Clean::BranchAt { ticket, .. } if ticket.branch.starts_with("kd/app/"))).expect("its branch goes");
    assert!(branch > removed, "the branch once nothing checks it out: {:?}", sim.cleaned);
    assert!(sim.state.ops.is_empty());
    assert_eq!(released(&sim), vec![(pane, false)], "its slot goes with its team");
}

/// A Close that takes a fork's pane before the binding came — its launch
/// cancelled at the start boundary, so no session of it ever ends — ends the
/// fork as one that did not finish, and waits for that end: nothing of the
/// fork outlives it. Both let go of the pane, the fork first: the Close's
/// comes only once the fork has ended, and the page's answer ends it.
#[test]
fn a_fork_whose_pane_a_close_takes_before_its_binding_is_taken_back_and_the_close_waits_for_it() {
    let (mut sim, fork, pane) = forked_up_to_its_binding();
    assert_eq!(sim.pending_matching(|cmd| matches!(cmd, Cmd::ReportBinding { .. })).len(), 1);

    let close = sim.close(close_agent(pane.0));
    sim.drive_leaving(&|cmd| matches!(cmd, Cmd::Release { .. }));
    let releasing: Vec<OpId> = sim.pending_matching(|cmd| matches!(cmd, Cmd::Release { .. })).into_iter().map(|due| due.id.op).collect();
    assert_eq!(releasing, vec![fork], "the fork's alone, the Close's after it");
    sim.drive();
    assert_eq!(released(&sim), vec![(pane, false), (pane, false)], "the fork's, then the Close's");
    assert!(matches!(sim.answer(close), Some(Answer::Accepted { .. })));
    assert!(
        sim.cleaned.contains(&Clean::Discard { plugin: "claude".into(), paths: vec!["/c/scratch".into(), "/c/copy".into()] }),
        "taken back as a fork that did not finish: {:?}",
        sim.cleaned
    );
    assert!(sim.state.ops.is_empty(), "neither the fork nor its close is left: {:#?}", sim.state.ops);
    assert!(sim.disk.is_empty());
    assert!(!sim.state.world.panes.contains_key(&pane));
}

/// A project closed while a fork into a worktree of its own waits for its
/// binding: the checkout made for the fork goes by the Close's consent —
/// deleted, with its branch, when the person ticked it; kept when not —
/// never by the fork's own undo. Its rows go either way.
#[test]
fn a_close_during_a_forks_binding_deletes_the_forks_checkout_by_its_consent_only() {
    for ticked in [true, false] {
        let (mut sim, _op, pane, checkout) = forked_into_its_own_worktree();
        // The dialog's one box: every folder it offers, or none.
        let offer = super::queries::close_project_offer(&sim.state, &test_project_id());
        let folder = offer.folders.iter().find(|folder| folder.path == checkout).expect("the fork's checkout is offered");
        let name = folder.branch.clone().expect("the fork's branch");
        assert!(name.starts_with("kd/app/"));
        let folders: Vec<Folder> = if ticked { offer.folders } else { Vec::new() };
        let close = sim.close(Intent::CloseProject { project: test_project_id(), consent: Consent { folders, ..Consent::default() } });
        // Its launch cancelled at the start boundary, the fork's pane is
        // never bound: nobody answers that report.
        sim.drive_leaving(&|cmd| matches!(cmd, Cmd::ReportBinding { .. }));
        assert!(matches!(sim.answer(close), Some(Answer::Accepted { .. })), "ticked {ticked}: {:?}", sim.answer(close));
        let removed = sim.cleaned.iter().filter(|clean| matches!(clean, Clean::Checkout { ticket, .. } if ticket.path == checkout)).count();
        assert_eq!(removed, usize::from(ticked), "ticked {ticked}: {:?}", sim.cleaned);
        if ticked {
            assert!(sim.cleaned.iter().any(|c| matches!(c, Clean::BranchAt { ticket, .. } if ticket.branch == name)), "{:?}", sim.cleaned);
        } else {
            assert!(!sim.cleaned.iter().any(|clean| matches!(clean, Clean::BranchAt { .. })), "{:?}", sim.cleaned);
        }
        assert!(sim.state.ops.is_empty(), "ticked {ticked}: {:#?}", sim.state.ops);
        assert!(!sim.state.world.panes.contains_key(&pane));
        assert!(sim.state.world.projects.is_empty());
    }
}

/// The fork's helpers in its own checkout: a process the hook left running
/// there stops before the checkout goes, and the scaffolding goes first.
#[test]
fn a_fork_rolled_back_stops_what_runs_in_its_checkout_and_removes_one_step_after_the_other() {
    let mut sim = Sim::booted();
    let ask = sim.intent(Intent::Continue {
        project: test_project_id(),
        landing: Landing::NewTeam { team: team("f"), site: Site::New { place: None, base: None, source: from_root() }, draft: draft() },
        source: SessionKey { agent: "claude".into(), session: "s1".into() },
        how: Continuation::Fork,
        member: draft(),
    });
    let mut checkout = None;
    for _ in 0..8 {
        sim.write_journals();
        for effect in sim.owed() {
            match effect {
                Effect::Probe { op, path, .. } => sim.send(planned(op, path, false)),
                Effect::CreateWorktree { op, ticket, .. } => {
                    checkout = Some(ticket.path.clone());
                    sim.send(Event::Created { op, result: Ok(birth()) });
                }
                _ => {}
            }
        }
        sim.apply(|cmd| !matches!(cmd, Cmd::Fork { .. }));
        sim.save();
    }
    let checkout = checkout.expect("the fork's worktree");
    let op = *sim.state.ops.keys().next().unwrap();
    assert!(matches!(sim.answer(ask), Some(Answer::Accepted { .. })), "a new team's fork is answered before its hook");
    // The hook runs past its deadline.
    sim.send(Event::Timer(Timer::Fork { op }));
    assert!(matches!(&sim.state.ops[&op].kind, Kind::Fork(fork) if fork.stage == ForkStage::Undoing));
    let cleans = |sim: &Sim| sim.owed().into_iter().filter(|effect| matches!(effect, Effect::Clean { .. })).count();
    // Its end arrives before its answer: nothing goes yet, the checkout
    // quiet as it is — the answer may still name what it made.
    sim.send(Event::HookEnded { op });
    sim.flush_journals();
    assert_eq!(cleans(&sim), 0, "the hook's answer is not in");
    // A helper the hook started registers late in the checkout; then the
    // late answer, with its lists: still nothing goes while the helper runs.
    let helper = sim.appear(LaunchOwner::Plugin { plugin: "claude".into(), project: test_project_id() }, None, Some(checkout.as_str()));
    sim.apply(|cmd| matches!(cmd, Cmd::Fork { .. }));
    sim.flush_journals();
    assert!(sim.owed().contains(&Effect::Stop { session: helper }), "the helper stops first");
    assert_eq!(cleans(&sim), 0, "neither the scaffolding nor the checkout while it runs");
    // Nothing new is let into the checkout meanwhile.
    let late = sim.next_ask();
    sim.send(Event::Lease { ask: late, lease: LeaseAsk::Launch { project: test_project_id(), owner: LaunchOwner::Plugin { plugin: "claude".into(), project: test_project_id() }, dir: Some(checkout.clone()) } });
    assert_eq!(sim.refusal(late), Some(Refusal::TargetLeaving));
    sim.send(Event::SessionEnded { session: helper });
    assert!(!sim.owed().iter().any(|e| matches!(e, Effect::Clean { .. })));
    sim.apply(changes_rows);
    sim.save();
    let discard = sim.owed().into_iter().find_map(|effect| match effect {
        Effect::Clean { op, step, how: Clean::Discard { paths, .. }, .. } => Some((op, step, paths)),
        _ => None,
    });
    let Some((op_id, step, paths)) = discard else { panic!("then the scaffolding goes: {:?}", sim.owed()) };
    assert_eq!(paths, vec!["/c/scratch".to_string(), "/c/copy".to_string()]);
    assert!(!sim.owed().iter().any(|effect| matches!(effect, Effect::Clean { how: Clean::Checkout { .. }, .. })), "one step after the other");
    sim.send(Event::StepDone { slot: None, attempt: 0, op: op_id, step, result: Ok(()) });
    sim.flush_journals();
    assert!(sim.owed().iter().any(|effect| matches!(effect, Effect::Clean { how: Clean::Checkout { .. }, .. })), "then the checkout goes");
}

/// A launch admitted into the fork's checkout before the fork was taken
/// back: taken to the start boundary — cancelled if its process does not
/// exist, stopped by id if it does — before the checkout goes.
#[test]
fn a_launch_admitted_into_a_forks_checkout_before_its_undo_goes_to_the_start_boundary() {
    let mut sim = Sim::booted();
    sim.intent(Intent::Continue {
        project: test_project_id(),
        landing: Landing::NewTeam { team: team("f"), site: Site::New { place: None, base: None, source: from_root() }, draft: draft() },
        source: SessionKey { agent: "claude".into(), session: "s1".into() },
        how: Continuation::Fork,
        member: draft(),
    });
    let mut checkout = None;
    for _ in 0..8 {
        sim.write_journals();
        for effect in sim.owed() {
            match effect {
                Effect::Probe { op, path, .. } => sim.send(planned(op, path, false)),
                Effect::CreateWorktree { op, ticket, .. } => {
                    checkout = Some(ticket.path.clone());
                    sim.send(Event::Created { op, result: Ok(birth()) });
                }
                _ => {}
            }
        }
        sim.apply(|cmd| !matches!(cmd, Cmd::Fork { .. }));
        sim.save();
    }
    let checkout = checkout.expect("the fork's worktree");
    let op = *sim.state.ops.keys().next().unwrap();
    // A helper's launch is admitted into the checkout while the hook runs.
    let owner = LaunchOwner::Plugin { plugin: "claude".into(), project: test_project_id() };
    let ask = sim.next_ask();
    sim.send(Event::Lease { ask, lease: LeaseAsk::Launch { project: test_project_id(), owner: owner.clone(), dir: Some(checkout.clone()) } });
    let Some(Answer::Leased { permit }) = sim.answer(ask) else { panic!() };
    let ask = sim.next_ask();
    sim.send(Event::Admit { ask, permit, owner: owner.clone(), dir: Some(checkout.clone()) });
    let Some(Answer::Admitted { attempt }) = sim.answer(ask) else { panic!() };
    // The hook fails; the fork is taken back.
    sim.reply(|cmd| matches!(cmd, Cmd::Fork { .. }), Outcome::Rejected { why: why("failed") });
    sim.send(Event::HookEnded { op });
    sim.flush_journals();
    assert!(sim.owed().contains(&Effect::Cancel { op, attempts: vec![attempt] }), "cancelled at the start boundary: {:?}", sim.owed());
    let removes_checkout = |sim: &Sim| sim.owed().iter().any(|effect| matches!(effect, Effect::Clean { how: Clean::Checkout { .. }, .. }));
    assert!(!removes_checkout(&sim), "not before the boundary's word");
    // Its process had started: awaited, then stopped by id.
    sim.send(Event::Cancelled { op, started: vec![attempt] });
    assert!(sim.timers().contains(&Event::Timer(Timer::Registration { op })));
    assert!(!removes_checkout(&sim));
    let session = sim.appear(owner, Some(attempt), Some(checkout.as_str()));
    assert!(sim.owed().contains(&Effect::Stop { session }));
    assert!(!removes_checkout(&sim));
    sim.send(Event::SessionEnded { session });
    assert!(!sim.owed().iter().any(|e| matches!(e, Effect::Clean { .. })));
    sim.apply(changes_rows);
    sim.save();
    sim.flush_journals();
    assert!(removes_checkout(&sim), "then the checkout goes");
}

/// A fork into a folder that is there, onto a new team: the hook is called
/// in that folder, and the team settles there — not in the project's own.
#[test]
fn a_fork_onto_a_new_team_in_an_existing_folder_calls_its_hook_there_and_settles_there() {
    let mut sim = Sim::booted();
    sim.intent(Intent::Continue {
        project: test_project_id(),
        landing: Landing::NewTeam { team: team("e"), site: Site::Existing { cwd: Dir::new("/repo") }, draft: draft() },
        source: SessionKey { agent: "claude".into(), session: "s1".into() },
        how: Continuation::Fork,
        member: draft(),
    });
    for _ in 0..6 {
        sim.write_journals();
        sim.apply(|cmd| !matches!(cmd, Cmd::Fork { .. }));
        sim.save();
    }
    let forks = sim.pending_matching(|cmd| matches!(cmd, Cmd::Fork { .. }));
    assert_eq!(forks.len(), 1, "the hook is called: {:?}", sim.pending());
    assert!(matches!(&forks[0].cmd, Cmd::Fork { cwd, .. } if cwd == &Dir::new("/repo")));
    sim.reply(|cmd| matches!(cmd, Cmd::Fork { .. }), Outcome::Forked { discard: Discard::default() });
    let op = forks[0].id.op;
    sim.send(Event::HookEnded { op });
    for _ in 0..4 {
        sim.write_journals();
        sim.apply(|cmd| !matches!(cmd, Cmd::SettleTeam { .. }));
        sim.save();
    }
    let settles = sim.pending_matching(|cmd| matches!(cmd, Cmd::SettleTeam { .. }));
    assert!(matches!(&settles[..], [due] if matches!(&due.cmd, Cmd::SettleTeam { cwd, .. } if cwd == &Dir::new("/repo"))), "{settles:?}");
}

#[test]
fn a_fork_hook_that_fails_takes_back_nothing_it_did_not_report() {
    let (mut sim, ask, op) = forking();
    sim.reply(|cmd| matches!(cmd, Cmd::Fork { .. }), Outcome::Rejected { why: why("failed") });
    sim.send(Event::HookEnded { op });
    assert_eq!(sim.refusal(ask), Some(Refusal::Rejected { why: why("failed") }));
    sim.drive();
    assert!(!sim.log.iter().any(|effect| matches!(effect, Effect::Clean { how: Clean::Discard { .. }, .. })), "a refused fork leaves the store untouched");
    assert!(sim.state.ops.is_empty());
}

/// A fork step that answers without carrying the conversation — neither
/// forked nor refused — leaves a fork that did not finish: said as its own
/// kind, no words of the machine's.
#[test]
fn a_fork_step_that_carried_nothing_is_a_fork_unfinished() {
    let (mut sim, ask, op) = forking();
    sim.reply(|cmd| matches!(cmd, Cmd::Fork { .. }), Outcome::Applied { revision: None });
    sim.send(Event::HookEnded { op });
    assert_eq!(sim.refusal(ask), Some(Refusal::ForkUnfinished));
}

// ---------------------------------------------------------------- the commit check

#[test]
fn a_write_from_a_forgotten_project_team_or_pane_is_refused_and_only_that() {
    let mut sim = Sim::booted();
    let forgotten = |sim: &Sim, team_name: Option<&str>, pane: Option<u64>| {
        let team = team_name.map(team);
        sim.state.forgotten.source(&test_project_id(), team.as_ref(), pane.map(PaneId).as_ref())
    };
    assert!(!forgotten(&sim, Some("1"), Some(2)));
    sim.intent(close_agent(2));
    sim.write_journals();
    assert!(forgotten(&sim, Some("1"), Some(2)), "the pane is forgotten");
    assert!(!forgotten(&sim, Some("1"), Some(1)), "its team and the other member are not");
    assert!(!forgotten(&sim, None, None));
    sim.close(Intent::CloseProject { project: test_project_id(), consent: Consent::default() });
    sim.drive();
    assert!(forgotten(&sim, None, None), "the whole project, once it is closed");
}

/// A launch that died with closes in its journal: what they end is forgotten
/// from the machine's start — before the deck has loaded, before any door
/// opens — so no write lands for it in the window before the handshake.
#[test]
fn the_journals_closes_are_forgotten_from_the_machines_start() {
    let close = |op: u64, project: &str, target: Target, teams: Vec<TeamId>, panes: Vec<PaneId>| Entry {
        op: OpId(op),
        project: ProjectId(project.into()),
        work: Work::Close { progress: Default::default(), target, teams, panes, consent: Consent::default(), removals: vec![], space: None },
        joined: vec![],
        commands: vec![],
        done: vec![],
    };
    let state = State::start(vec![
        close(1, "ws-gone", Target::Project, vec![team("g")], vec![PaneId(5)]),
        close(2, "ws-b", Target::Team { team: team("d") }, vec![team("d")], vec![PaneId(6)]),
        close(3, "ws-b", Target::Agent { pane: PaneId(7) }, vec![], vec![PaneId(7)]),
    ]);
    let forgotten = &snapshot(&state).forgotten;
    assert!(forgotten.projects.contains(&ProjectId("ws-gone".into())));
    assert_eq!(forgotten.teams, [team("d"), team("g")].into_iter().collect());
    assert_eq!(forgotten.panes, [PaneId(5), PaneId(6), PaneId(7)].into_iter().collect());
    assert!(!forgotten.projects.contains(&ProjectId("ws-b".into())), "a team's or an agent's close forgets no project");
    assert!(state.forgotten.source(&ProjectId("ws-b".into()), Some(&team("d")), None), "the commit check refuses now");
}

// ---------------------------------------------------------------- the snapshot

#[test]
fn the_snapshot_says_a_team_is_leaving_and_closes_its_gates() {
    let mut sim = Sim::booted();
    sim.close(disband("1", Consent::default()));
    let snap = snapshot(&sim.state);
    assert_eq!(snap.teams[&team("1")], TeamPhase::Leaving);
    assert_eq!(snap.gates[&team("1")], TeamGates { add_member: Some(Refusal::TargetLeaving), close: Some(Refusal::AlreadyClosing), retry: Some(Refusal::NotFound) });
    assert_eq!(snap.gates[&team("r")], TeamGates { add_member: None, close: None, retry: Some(Refusal::NotFound) });
}

/// Each gate is the refusal its intent then meets — the offer and the
/// answer read one rule.
#[test]
fn a_gate_says_exactly_what_its_intent_then_meets() {
    let gate_then_intent = |sim: &mut Sim, name: &str| {
        let gates = snapshot(&sim.state).gates[&team(name)].clone();
        let seat = sim.intent(seat(name));
        let retry = sim.intent(Intent::Retry { project: test_project_id(), team: team(name) });
        let close = sim.close(disband(name, Consent::default()));
        assert_eq!((sim.refusal(seat), sim.refusal(close), sim.refusal(retry)), (gates.add_member.clone(), gates.close.clone(), gates.retry.clone()), "{name}");
        gates
    };

    let mut sim = Sim::booted();
    sim.close(disband("1", Consent::default()));
    assert_eq!(gate_then_intent(&mut sim, "1").add_member, Some(Refusal::TargetLeaving));

    // An archive under way: nothing lands and no creation is retried, but a
    // Close takes the archive over.
    let mut facts = deck();
    facts.projects[0].teams.push(TeamFacts { common: None, id: team("p"), at: TeamAtFacts::Provisioning { repo: Some(Dir::new("/repo")), base: None, path: Dir::new("/wt/kd-app-5"), branch: Some("kd/app/5".into()) } });
    let mut sim = Sim::booted_with(facts.clone(), Vec::new());
    sim.drive();
    sim.intent(Intent::Archive { project: test_project_id() });
    let gates = gate_then_intent(&mut sim, "p");
    assert_eq!((gates.add_member, gates.retry), (Some(Refusal::Archived), Some(Refusal::Archived)));
    assert_eq!(gates.close, None);

    // A retry under way: a second one is busy.
    let mut sim = Sim::booted_with(facts, Vec::new());
    sim.drive();
    sim.intent(Intent::Retry { project: test_project_id(), team: team("p") });
    assert_eq!(snapshot(&sim.state).gates[&team("p")].retry, Some(Refusal::Busy));

    // A deck too new to work on only shows: every gate is the barrier.
    let mut view = Sim::new(Vec::new());
    let ask = view.next_ask();
    view.send(Event::Handshake { ask, deck: deck(), load: Load::Newer , starts: None });
    let barrier = Some(Refusal::BarrierUp);
    assert_eq!(snapshot(&view.state).gates[&team("r")], TeamGates { add_member: barrier.clone(), close: barrier.clone(), retry: barrier });
}

/// A Close dialog says the refusal its confirm would meet — the same rule.
#[test]
fn a_close_previews_exactly_the_refusal_its_confirm_meets() {
    let same = |sim: &mut Sim, intent: Intent| {
        let previewed = shown(sim, &intent).refusal;
        let ask = sim.intent(intent);
        assert_eq!(previewed, sim.refusal(ask));
        previewed
    };
    // A suspend holds the pane: busy, not «already closing».
    let mut sim = Sim::booted();
    sim.intent(Intent::Suspend { project: test_project_id(), pane: PaneId(3) });
    assert_eq!(same(&mut sim, close_agent(3)), Some(Refusal::Busy));

    // A team of another project, named under this one: not found.
    let mut facts = deck();
    facts.projects.push(ProjectFacts {
        folders: vec![plain("root", "/other", None)],
        mark: None,
        id: ProjectId("ws-b".into()),
        name: "other".into(),
        worktree_base: None,
        archived: false,
        archiving: false,
        teams: vec![],
        panes: vec![],
    });
    let mut sim = Sim::booted_with(facts, Vec::new());
    sim.drive();
    let elsewhere = Intent::Disband { project: ProjectId("ws-b".into()), team: team("1"), consent: Consent::default() };
    assert_eq!(same(&mut sim, elsewhere), Some(Refusal::NotFound));

    // An archive under way: archived, for a second archive.
    let mut sim = Sim::booted();
    sim.intent(Intent::Archive { project: test_project_id() });
    assert_eq!(same(&mut sim, Intent::Archive { project: test_project_id() }), Some(Refusal::Archived));
}

#[test]
fn a_seat_on_a_team_of_another_project_is_refused_as_not_found() {
    let mut sim = Sim::booted();
    let ask = sim.intent(Intent::Seat { project: ProjectId("elsewhere".into()), team: team("r"), member: draft() });
    assert_eq!(sim.refusal(ask), Some(Refusal::NotFound));
}

// ---------------------------------------------------------------- which operations are over

#[test]
fn an_operation_is_over_once_its_entry_is_off_the_journal_and_not_before() {
    let mut sim = Sim::booted();
    let before = snapshot(&sim.state).operations;
    let ask = sim.close(close_agent(2));
    sim.write_journals();
    let op = sim.accepted_op(ask);
    // A snapshot from before it was begun says nothing of it.
    assert!(op >= before.begun_below, "{before:?}");
    let begun = snapshot(&sim.state).operations;
    assert!(op < begun.begun_below, "{begun:?}");
    assert_eq!(begun.open, [op]);
    // Its work done, its entry still on the journal: not over.
    sim.keep_entries = true;
    sim.drive();
    assert!(sim.owed().iter().any(|effect| matches!(effect, Effect::RemoveJournal { op: removing, .. } if *removing == op)), "{:?}", sim.owed());
    assert_eq!(snapshot(&sim.state).operations.open, [op]);
    sim.keep_entries = false;
    sim.drive();
    let over = snapshot(&sim.state).operations;
    assert!(op < over.begun_below && over.open.is_empty(), "{over:?}");
}

#[test]
fn operations_are_over_each_as_it_ends_whatever_their_order() {
    let mut sim = Sim::booted();
    let first = sim.close(close_agent(2));
    let second = sim.close(close_agent(3));
    sim.write_journals();
    let (first, second) = (sim.accepted_op(first), sim.accepted_op(second));
    assert!(first < second);
    // The first waits on the deck; the second, begun after it, ends first.
    sim.drive_leaving(&|cmd| matches!(cmd, Cmd::RemovePane { pane, .. } if *pane == PaneId(2)));
    let operations = snapshot(&sim.state).operations;
    assert!(second < operations.begun_below, "{operations:?}");
    assert_eq!(operations.open, [first]);
    sim.drive();
    let operations = snapshot(&sim.state).operations;
    assert!(first < operations.begun_below && operations.open.is_empty(), "{operations:?}");
}

/// An operation refused once begun — its first write failed — is over when
/// its rollback ends; one whose rollback left its entry on the journal is
/// not, for the next launch finishes it.
#[test]
fn an_operation_refused_once_begun_is_over_only_once_its_entry_is_gone() {
    let begin = |sim: &mut Sim| {
        let ask = sim.intent(close_agent(2));
        let Some(Effect::WriteJournal { op, attempt, .. }) = sim.owed().into_iter().find(|effect| matches!(effect, Effect::WriteJournal { .. })) else { panic!() };
        sim.send(Event::JournalWritten { op, attempt, result: Err("disk full".into()) });
        let Some(Effect::RemoveJournal { attempt, .. }) = sim.owed().into_iter().find(|effect| matches!(effect, Effect::RemoveJournal { .. })) else { panic!("a rollback") };
        assert_eq!(snapshot(&sim.state).operations.open, [op], "rolling back");
        (ask, op, attempt)
    };

    let mut sim = Sim::booted();
    let (ask, op, attempt) = begin(&mut sim);
    sim.send(Event::JournalRemoved { op, attempt, result: Ok(()) });
    assert_eq!(sim.refusal(ask), Some(Refusal::JournalUnavailable));
    let operations = snapshot(&sim.state).operations;
    assert!(op < operations.begun_below && operations.open.is_empty(), "{operations:?}");

    let mut sim = Sim::booted();
    let (ask, op, attempt) = begin(&mut sim);
    sim.send(Event::JournalRemoved { op, attempt, result: Err("read-only".into()) });
    assert_eq!(sim.refusal(ask), Some(Refusal::JournalStuck));
    assert_eq!(snapshot(&sim.state).operations.open, [op]);
}

/// Open from the start: before the boot restores it, as it finishes.
#[test]
fn an_operation_restored_from_the_journal_is_open_until_it_ends() {
    let close = Entry {
        op: OpId(7),
        project: test_project_id(),
        work: Work::Close {
            progress: Default::default(),
            target: Target::Agent { pane: PaneId(1) },
            teams: vec![],
            panes: vec![PaneId(1)],
            consent: Consent::default(),
            removals: vec![],
            space: None,
        },
        joined: vec![],
        commands: vec![],
        done: vec![],
    };
    let waiting = snapshot(&Sim::new(vec![close.clone()]).state).operations;
    assert!(OpId(7) < waiting.begun_below, "{waiting:?}");
    assert_eq!(waiting.open, [OpId(7)], "before the boot");
    let mut sim = Sim::booted_with(deck(), vec![close]);
    let operations = snapshot(&sim.state).operations;
    assert!(OpId(7) < operations.begun_below, "{operations:?}");
    assert!(operations.open.contains(&OpId(7)), "{operations:?}");
    sim.drive();
    let operations = snapshot(&sim.state).operations;
    assert!(OpId(7) < operations.begun_below && operations.open.is_empty(), "{operations:?}");
}

/// A snapshot an older build sent, before it said which operations are
/// over, still reads — as one that says none is.
#[test]
fn a_snapshot_without_its_operations_reads_as_saying_none_is_over() {
    let sim = Sim::new(Vec::new());
    let mut old = serde_json::to_value(snapshot(&sim.state)).unwrap();
    old.as_object_mut().unwrap().remove("operations").expect("a snapshot says its operations");
    let read: Snapshot = serde_json::from_value(old).unwrap();
    assert_eq!(read.operations, Operations { begun_below: OpId(0), open: Vec::new() });
}

// ------------------------------------------------------- acceptance: races with Close

fn relocate_to_root(pane: u64) -> Intent {
    Intent::Relocate { project: test_project_id(), pane: PaneId(pane), to: team("r"), role: None }
}

/// The close entry the machine writes, once it writes one.
fn close_entry_panes(sim: &Sim) -> Option<Vec<PaneId>> {
    sim.owed().into_iter().find_map(|effect| match effect {
        Effect::WriteJournal { entry, .. } => match entry.work {
            Work::Close { panes, .. } => Some(panes),
            _ => None,
        },
        _ => None,
    })
}

#[test]
fn a_close_waits_for_a_relocate_begun_before_it_and_takes_the_membership_its_answer_left() {
    let mut sim = Sim::booted();
    let moved = sim.intent(relocate_to_root(2));
    let close = sim.close(disband("1", Consent::default()));
    assert_eq!(sim.refusal(close), None);
    // The owner has not answered — it may be stopped: the close waits.
    assert_eq!(close_entry_panes(&sim), None, "no entry while the move is unanswered");
    // Applied is not enough: the membership counts once it is on disk.
    sim.apply(|cmd| matches!(cmd, Cmd::MovePane { .. }));
    assert!(matches!(sim.answer(moved), Some(Answer::Accepted { .. })));
    assert_eq!(close_entry_panes(&sim), None, "applied, not yet saved");
    sim.save();
    assert_eq!(close_entry_panes(&sim), Some(vec![PaneId(1)]), "the moved member left with its answer");
    sim.drive();
    assert_eq!(sim.state.world.panes[&PaneId(2)].team, team("r"), "the moved member stays, on the root team");
    assert_eq!(sim.carried.iter().filter(|cmd| matches!(cmd, Cmd::MovePane { .. })).count(), 1, "the move is not sent again");
}

#[test]
fn a_relocate_onto_a_team_being_closed_is_refused() {
    let mut sim = Sim::booted();
    sim.close(disband("r", Consent::default()));
    let moved = sim.intent(relocate_to_root(2));
    assert_eq!(sim.refusal(moved), Some(Refusal::TargetLeaving));
    sim.drive();
    assert_eq!(sim.state.world.panes[&PaneId(2)].team, team("1"), "it stays where it was");
}

#[test]
fn one_conversation_resumed_twice_is_taken_once() {
    let mut sim = Sim::starting(root_facts());
    let first = sim.intent(resume_history());
    let second = sim.intent(resume_history());
    assert_eq!(sim.refusal(first), None);
    assert_eq!(sim.refusal(second), Some(Refusal::Busy));
    sim.drive();
    assert_eq!(sim.carried.iter().filter(|cmd| matches!(cmd, Cmd::AddPane { .. })).count(), 1, "one pane holds it");
}

/// A resume and two forks of the same session keep their own drafts.
#[test]
fn every_continuation_hands_its_own_draft_to_the_build_of_its_plan() {
    let mut sim = Sim::starting(root_facts());
    let asks = [
        (history_landing("r", "/repo"), Continuation::Resume, "resume onto r"),
        (Landing::Team { team: team("r") }, Continuation::Fork, "first fork"),
        (Landing::Team { team: team("r") }, Continuation::Fork, "second fork"),
    ];
    for (landing, how, name) in asks {
        let member = Draft(json!({ "agentType": "cli-a", "name": name }));
        let ask = sim.intent(Intent::Continue { project: test_project_id(), landing, source: conversation(), how, member });
        assert_eq!(sim.refusal(ask), None, "{name}");
    }
    let builds = |cmd: &Cmd| matches!(cmd, Cmd::Fork { .. } | Cmd::PrepareResume { .. });
    for _ in 0..6 {
        sim.flush_journals();
        sim.apply(|cmd| !builds(cmd));
        sim.save();
    }
    // The ops are minted in the order of their asks.
    let mut built: Vec<(OpId, String)> = sim
        .pending_matching(builds)
        .into_iter()
        .map(|due| match &due.cmd {
            Cmd::Fork { draft, .. } | Cmd::PrepareResume { draft, .. } => (due.id.op, draft.0["name"].as_str().unwrap_or("no draft").to_string()),
            _ => unreachable!(),
        })
        .collect();
    built.sort();
    let names: Vec<&str> = built.iter().map(|(_, name)| name.as_str()).collect();
    assert_eq!(names, ["resume onto r", "first fork", "second fork"]);
}

#[test]
fn a_write_from_a_disbanded_team_is_refused_while_its_project_lives() {
    let mut sim = Sim::booted();
    sim.close(disband("1", Consent::default()));
    sim.drive();
    let forgotten = |team_name: Option<&str>| sim.state.forgotten.source(&test_project_id(), team_name.map(team).as_ref(), None);
    assert!(forgotten(Some("1")), "the disbanded team's artifact write");
    assert!(!forgotten(Some("r")), "the team that stays");
    assert!(!forgotten(None), "the project's own");
}

#[test]
fn disband_and_archive_keep_the_project_tasks() {
    let mut sim = Sim::booted();
    sim.close(disband("1", Consent::default()));
    sim.drive();
    let deletes = sim.carried.iter().filter(|cmd| matches!(cmd, Cmd::DeleteTeamTasks { .. })).count();
    assert_eq!(deletes, 0);

    let mut sim = Sim::booted();
    sim.intent(Intent::Archive { project: test_project_id() });
    sim.drive();
    assert!(sim.carried.iter().all(|cmd| !matches!(cmd, Cmd::DeleteTeamTasks { .. } | Cmd::ForgetBoards { .. })), "{:?}", sim.carried);
}

#[test]
fn an_archive_takes_the_plantings_back_keeps_folders_and_layout_and_restore_brings_it_back() {
    let mut sim = Sim::booted();
    sim.intent(Intent::Archive { project: test_project_id() });
    sim.drive();
    assert!(sim.cleaned.contains(&Clean::Disarm { dir: Dir::new("/wt/kd-app-1") }), "the plantings go, as today: {:?}", sim.cleaned);
    assert!(!sim.cleaned.iter().any(|clean| matches!(clean, Clean::Checkout { .. } | Clean::BranchAt { .. } | Clean::Stores { .. })));
    assert!(sim.carried.contains(&Cmd::MarkArchived { project: test_project_id(), panes: vec![PaneId(1), PaneId(2), PaneId(3)], park: vec![] }));
    assert!(!sim.carried.iter().any(|cmd| matches!(cmd, Cmd::RemovePane { .. } | Cmd::RemoveTeam { .. })), "the layout stays");
    assert_eq!(sim.state.world.panes.len(), 3);

    let restore = sim.intent(Intent::Restore { project: test_project_id() });
    sim.drive();
    assert!(matches!(sim.answer(restore), Some(Answer::Accepted { .. })));
    assert!(sim.carried.contains(&Cmd::ClearArchived { project: test_project_id() }));
    assert!(!sim.state.world.projects[&test_project_id()].archived);
    assert_eq!(sim.state.world.members(&team("1")), vec![PaneId(1), PaneId(2)]);
}

/// Whether this operation took back what is planted in the project's own
/// folder, where `deck` has team r with pane 3.
fn root_disarmed(facts: DeckFacts, intent: Intent) -> bool {
    let mut sim = Sim::booted_with(facts, Vec::new());
    sim.drive();
    sim.close(intent);
    sim.drive();
    assert!(sim.state.ops.is_empty(), "it ran to its end: {:?}", sim.state.ops);
    sim.cleaned.contains(&Clean::Disarm { dir: Dir::new("/repo") })
}

/// A second project on the first one's folder, with a team and a pane there.
fn with_a_neighbour_in_the_root(mut facts: DeckFacts) -> DeckFacts {
    let mut neighbour = facts.projects[0].clone();
    neighbour.id = ProjectId("ws-neighbour".into());
    neighbour.teams = vec![TeamFacts { common: None, id: team("n"), at: TeamAtFacts::Attached { cwd: Dir::new("/repo"), branch: None } }];
    neighbour.panes = vec![pane_facts(9, "n")];
    facts.projects.push(neighbour);
    facts
}

#[test]
fn plantings_in_the_project_folder_stay_while_anyone_else_is_in_it() {
    let mut two_panes = deck();
    two_panes.projects[0].panes.push(pane_facts(4, "r"));
    assert!(!root_disarmed(two_panes, close_agent(3)), "pane 4 still works there");

    let mut two_teams = deck();
    two_teams.projects[0].teams.push(TeamFacts { common: None, id: team("x"), at: TeamAtFacts::Attached { cwd: Dir::new("/repo"), branch: None } });
    two_teams.projects[0].panes.push(pane_facts(5, "x"));
    assert!(!root_disarmed(two_teams, disband("x", Consent::default())), "team r still works there");

    let shared = || with_a_neighbour_in_the_root(deck());
    assert!(!root_disarmed(shared(), close_project()), "the neighbour's stay when the project closes");
    assert!(!root_disarmed(shared(), Intent::Archive { project: test_project_id() }), "and when it is put away");
}

#[test]
fn plantings_in_the_project_folder_go_with_the_last_to_leave_it() {
    assert!(root_disarmed(deck(), disband("r", Consent::default())), "its last team");
    assert!(root_disarmed(deck(), close_project()), "the project itself");
    assert!(root_disarmed(deck(), Intent::Archive { project: test_project_id() }), "put away");
}

/// An archive ends every process of the project, keeps every pane and
/// team where it stood, and lets go of each pane's slot.
#[test]
fn an_archive_stops_every_session_of_its_project_and_keeps_the_layout() {
    let mut sim = Sim::booted();
    let sessions: Vec<SessionId> =
        [(1, "/wt/kd-app-1"), (3, "/repo")].into_iter().map(|(pane, dir)| sim.appear(LaunchOwner::Pane { pane: PaneId(pane) }, None, Some(dir))).collect();
    let ask = sim.intent(Intent::Archive { project: test_project_id() });
    sim.drive();
    assert!(matches!(sim.answer(ask), Some(Answer::Accepted { .. })));
    for session in &sessions {
        assert!(sim.state.sessions[session].ended(), "{session:?} stopped, and over");
    }
    assert!(sim.state.world.projects[&test_project_id()].archived);
    assert_eq!(sim.state.world.panes.len(), 3, "every pane stays");
    assert_eq!(sim.state.world.members(&team("1")), vec![PaneId(1), PaneId(2)], "and every team");
    assert_eq!(released(&sim), vec![(PaneId(1), false), (PaneId(2), false), (PaneId(3), false)]);
}

/// The deck says a project is put away only once all of its archive is
/// done — its sessions stopped, its rows marked, its plantings back — and
/// says it once. Until then it reads as being put away, which is what a next
/// launch finishes.
#[test]
fn an_archive_settles_the_deck_last_and_once() {
    let mut sim = Sim::booted();
    sim.intent(Intent::Archive { project: test_project_id() });
    sim.drive();
    let at = |wanted: &Cmd| sim.carried.iter().position(|cmd| cmd == wanted);
    let marked = at(&Cmd::MarkArchived { project: test_project_id(), panes: vec![PaneId(1), PaneId(2), PaneId(3)], park: vec![] }).expect("marked");
    let settled = at(&Cmd::SettleArchive { project: test_project_id(), disarm_owed: false }).expect("settled");
    assert!(settled > marked, "{:?}", sim.carried);
    assert!(sim.cleaned.iter().any(|clean| matches!(clean, Clean::Disarm { .. })), "its plantings went first");
    assert_eq!(sim.carried.iter().filter(|cmd| matches!(cmd, Cmd::SettleArchive { .. })).count(), 1);
    assert!(sim.state.ops.is_empty());
}

/// The agents an archive leaves suspended are named once, by the machine:
/// each local one it stops. Not one already suspended (its own date stays),
/// not a remote one (its agent is its server's), not one on a team whose
/// creation failed (no agent stands behind it). The dialog's preview says
/// the same list the deck is told to mark, and the machine's world marks it.
#[test]
fn an_archive_names_the_agents_it_leaves_suspended_and_its_preview_says_the_same() {
    let mut facts = deck();
    let panes = &mut facts.projects[0].panes;
    panes[0].suspended = true;
    panes[1].remote = true;
    facts.projects[0].teams.push(TeamFacts { common: None, id: team("f"), at: TeamAtFacts::Provisioning { repo: Some(Dir::new("/repo")), base: None, path: Dir::new("/wt/kd-app-9"), branch: Some("kd/app/9".into()) } });
    facts.projects[0].panes.push(pane_facts(4, "f"));
    let mut sim = Sim::booted_with(facts, Vec::new());
    assert_eq!(sim.state.world.teams[&team("f")].at, crate::domain::world::TeamAt::Failed { ticket: crate::domain::journal::Ticket { plan: None, birth: None, issue: None, repo: Dir::new("/repo"), path: Dir::new("/wt/kd-app-9"), branch: "kd/app/9".into(), base: None } });

    let intent = Intent::Archive { project: test_project_id() };
    assert_eq!(super::queries::preview(&sim.state, &intent).stops, vec![PaneId(3)]);
    sim.intent(intent);
    sim.drive();
    let named: Vec<&Cmd> = sim.carried.iter().filter(|cmd| matches!(cmd, Cmd::MarkArchived { .. })).collect();
    assert_eq!(named, vec![&Cmd::MarkArchived { project: test_project_id(), panes: vec![PaneId(3)], park: vec![PaneId(2)] }]);
    let suspended = |n: u64| sim.state.world.panes[&PaneId(n)].suspended;
    assert_eq!((suspended(1), suspended(2), suspended(3), suspended(4)), (true, false, true, false));
}

/// After a restore, an agent the archive stopped is suspended as the deck
/// shows it — and comes back when resumed, in the same launch.
#[test]
fn an_agent_an_archive_stopped_is_resumed_after_the_restore() {
    let mut sim = Sim::booted();
    sim.intent(Intent::Archive { project: test_project_id() });
    sim.drive();
    let restore = sim.intent(Intent::Restore { project: test_project_id() });
    sim.drive();
    assert!(matches!(sim.answer(restore), Some(Answer::Accepted { .. })));
    let resume = sim.intent(Intent::Resume { project: test_project_id(), pane: PaneId(3) });
    sim.drive();
    assert!(matches!(sim.answer(resume), Some(Answer::Accepted { .. })), "{:?}", sim.answer(resume));
    assert!(sim.carried.contains(&Cmd::ClearSuspended { project: test_project_id(), pane: PaneId(3) }));
}

/// An archive whose plantings would not all come out is put away all the
/// same, owing that: the deck is told, and only once it holds it is the
/// archive owed to the next launch — never owed while the deck still shows
/// it as being put away.
#[test]
fn an_archive_whose_plantings_would_not_come_out_settles_the_deck_owing_it_then_is_owed() {
    let mut sim = Sim::booted();
    sim.intent(Intent::Archive { project: test_project_id() });
    let disarm_fails = failing(|how| matches!(how, Clean::Disarm { .. }));
    for _ in 0..100 {
        let progressed = sim.round_with(&disarm_fails);
        let saved = sim.state.saved;
        if let Some(op) = sim.state.ops.values().find(|op| op.owed) {
            let said = op.sent.iter().any(|sent| sent.cmd == Cmd::SettleArchive { project: test_project_id(), disarm_owed: true } && sent.settled(saved));
            assert!(said, "owed before the deck holds the settle: {:?}", op.sent);
        }
        if !progressed {
            break;
        }
    }
    let settles: Vec<&Cmd> = sim.carried.iter().filter(|cmd| matches!(cmd, Cmd::SettleArchive { .. })).collect();
    assert_eq!(settles, vec![&Cmd::SettleArchive { project: test_project_id(), disarm_owed: true }]);
    assert!(sim.state.ops.values().next().is_some_and(|op| op.owed), "owed to the next launch");
    assert_eq!(sim.disk.len(), 1, "its entry stays for the next launch");
    // Put away, as the deck shows it, not being put away.
    assert_eq!(super::snapshot::snapshot(&sim.state).projects[&test_project_id()], super::snapshot::ProjectPhase::Archived);
}

/// The next launch takes an owed archive up again from its entry: done this
/// time, it settles the deck again, owing nothing, and ends; failing again,
/// it says nothing new — the deck already holds what is owed.
#[test]
fn an_owed_archive_settles_again_once_its_retry_is_done_and_not_while_it_still_fails() {
    let disarm_fails = failing(|how| matches!(how, Clean::Disarm { .. }));
    let mut first = Sim::booted();
    first.intent(Intent::Archive { project: test_project_id() });
    first.drive_with(&disarm_fails);
    let entries: Vec<Entry> = first.disk.values().cloned().collect();
    let mut facts = deck();
    facts.projects[0].archived = true;
    // Cold hydration keeps the archive and drops the previous session's pauses.
    assert!(facts.projects[0].panes.iter().all(|pane| !pane.suspended));

    let mut failing_again = Sim::booted_with(facts.clone(), entries.clone());
    failing_again.drive_with(&disarm_fails);
    assert!(!failing_again.carried.iter().any(|cmd| matches!(cmd, Cmd::SettleArchive { .. })), "{:?}", failing_again.carried);
    assert!(failing_again.state.ops.values().next().is_some_and(|op| op.owed));

    let mut done = Sim::booted_with(facts, entries);
    done.drive();
    assert!(done.carried.contains(&Cmd::SettleArchive { project: test_project_id(), disarm_owed: false }), "{:?}", done.carried);
    assert!(done.state.ops.is_empty());
    assert!(done.disk.is_empty());
    let ask = done.intent(Intent::Restore { project: test_project_id() });
    done.drive();
    done.accepted_op(ask);
    assert!(!done.state.world.projects[&test_project_id()].archived);
    assert!(done.state.world.panes.values().all(|pane| !pane.suspended));
}

/// A Restore takes an owed archive over: the archive ends and its entry
/// goes, and the project comes back. One still under way stays busy.
#[test]
fn a_restore_takes_an_owed_archive_over_and_brings_the_project_back() {
    let mut sim = Sim::booted();
    let disarm_fails = failing(|how| matches!(how, Clean::Disarm { .. }));
    sim.intent(Intent::Archive { project: test_project_id() });
    sim.round_with(&disarm_fails);
    // Under way, it is busy.
    let early = sim.intent(Intent::Restore { project: test_project_id() });
    assert_eq!(sim.refusal(early), Some(Refusal::Busy));

    sim.drive_with(&disarm_fails);
    assert!(sim.state.ops.values().next().is_some_and(|op| op.owed));
    let restore = sim.intent(Intent::Restore { project: test_project_id() });
    assert!(sim.pending_matching(|cmd| matches!(cmd, Cmd::ClearArchived { .. })).is_empty());
    assert_eq!(sim.answer(restore), None);
    sim.drive();
    assert!(matches!(sim.answer(restore), Some(Answer::Accepted { .. })), "{:?}", sim.answer(restore));
    assert!(sim.carried.contains(&Cmd::ClearArchived { project: test_project_id() }));
    assert!(!sim.state.world.projects[&test_project_id()].archived);
    assert!(sim.state.ops.is_empty(), "the owed archive ended: {:?}", sim.state.ops);
    assert!(sim.disk.is_empty(), "its entry went");
}

#[test]
fn a_restore_cannot_leave_behind_a_journal_that_would_archive_the_project_again() {
    let mut sim = Sim::booted();
    sim.intent(Intent::Archive { project: test_project_id() });
    sim.drive_with(&failing(|how| matches!(how, Clean::Disarm { .. })));
    sim.keep_entries = true;
    let restore = sim.intent(Intent::Restore { project: test_project_id() });
    sim.drive();
    let Some(Effect::RemoveJournal { op, attempt, .. }) = sim.owed().into_iter().find(|e| matches!(e, Effect::RemoveJournal { .. })) else { panic!() };
    sim.send(Event::JournalRemoved { op, attempt, result: Err("read-only".into()) });
    assert_eq!(sim.refusal(restore), Some(Refusal::JournalStuck));
    assert!(sim.state.world.projects[&test_project_id()].archived);
    assert!(!sim.carried.iter().any(|cmd| matches!(cmd, Cmd::ClearArchived { .. })));
    assert!(sim.disk.contains_key(&op));
    assert_eq!(snapshot(&sim.state).projects[&test_project_id()], ProjectPhase::Archived);

    let retry = sim.intent(Intent::Restore { project: test_project_id() });
    let Some(Effect::RemoveJournal { attempt: next, .. }) = sim.owed().into_iter().find(|e| matches!(e, Effect::RemoveJournal { .. })) else { panic!() };
    assert!(next > attempt);
    sim.send(Event::JournalRemoved { op, attempt, result: Ok(()) });
    assert!(sim.answer(retry).is_none());
    assert!(sim.pending_matching(|cmd| matches!(cmd, Cmd::ClearArchived { .. })).is_empty());
    sim.keep_entries = false;
    sim.drive();
    sim.accepted_op(retry);
    assert!(sim.disk.is_empty() && !sim.state.world.projects[&test_project_id()].archived);
}

/// The deck said an archive was under way and no entry is left of it: the
/// launch finishes it, and settles the deck.
#[test]
fn an_archive_the_deck_left_under_way_is_finished_and_settled_at_boot() {
    let mut facts = deck();
    facts.projects[0].archiving = true;
    let mut sim = Sim::booted_with(facts, Vec::new());
    sim.drive();
    assert!(sim.carried.contains(&Cmd::SettleArchive { project: test_project_id(), disarm_owed: false }), "{:?}", sim.carried);
    assert!(sim.state.ops.is_empty());
}

/// A Close that takes an archive over takes its project away: there is
/// nothing left to say is put away.
#[test]
fn an_archive_a_close_takes_over_settles_nothing() {
    let mut sim = Sim::booted();
    sim.intent(Intent::Archive { project: test_project_id() });
    sim.write_journals();
    sim.close(Intent::CloseProject { project: test_project_id(), consent: Consent::default() });
    sim.drive();
    assert!(!sim.carried.iter().any(|cmd| matches!(cmd, Cmd::SettleArchive { .. })), "{:?}", sim.carried);
    assert!(sim.state.world.projects.is_empty());
}

/// Nothing is restarted, suspended or resumed in a project put away.
#[test]
fn a_pane_of_an_archived_project_is_not_restarted_suspended_or_resumed() {
    let mut sim = Sim::booted();
    sim.intent(Intent::Archive { project: test_project_id() });
    sim.drive();
    for intent in [
        Intent::Restart { project: test_project_id(), target: stale_restart(), pane: PaneId(1), mode: RestartMode::Resume },
        Intent::Suspend { project: test_project_id(), pane: PaneId(2) },
        Intent::Resume { project: test_project_id(), pane: PaneId(1) },
    ] {
        let ask = sim.intent(intent.clone());
        assert_eq!(sim.refusal(ask), Some(Refusal::Archived), "{intent:?}");
    }
}

/// One exclusive operation on a project at a time, and only a Close takes
/// over a creation: an archive asked while a team is being created hears
/// «busy» — main's archive waited the creation out; the lifecycle design
/// chose this instead — and goes once the creation is done, putting away
/// what landed with the rest.
#[test]
fn an_archive_asked_while_a_team_is_being_created_hears_busy_and_goes_once_it_is_made() {
    let mut sim = Sim::booted();
    sim.intent(Intent::CreateTeam { project: test_project_id(), team: team("n"), site: Site::New { place: None, base: None, source: from_root() }, draft: draft(), members: vec![] });
    for _ in 0..3 {
        sim.write_journals();
        for effect in sim.owed() {
            if let Effect::Probe { op, path, .. } = effect {
                sim.send(planned(op, path, false));
            }
        }
        sim.apply(|_| true);
        sim.save();
    }
    assert!(sim.owed().iter().any(|effect| matches!(effect, Effect::CreateWorktree { .. })), "git is out");
    let early = sim.intent(Intent::Archive { project: test_project_id() });
    assert_eq!(sim.refusal(early), Some(Refusal::Busy));
    sim.drive();
    let archive = sim.intent(Intent::Archive { project: test_project_id() });
    sim.drive();
    assert!(matches!(sim.answer(archive), Some(Answer::Accepted { .. })));
    assert!(sim.state.ops.is_empty(), "{:?}", sim.state.ops);
    assert!(sim.state.world.projects[&test_project_id()].archived);
    assert!(sim.state.world.teams.contains_key(&team("n")), "what landed stays, put away with the rest");
}

/// A resume asked while the pane's suspend is still under way hears «busy»,
/// not «nothing to resume»: the pane is marked suspended only once it is
/// over. Once it is, the resume goes.
#[test]
fn a_resume_while_the_suspend_is_under_way_hears_busy_and_goes_once_it_is_over() {
    let mut sim = Sim::booted();
    sim.appear(LaunchOwner::Pane { pane: PaneId(1) }, None, Some("/wt/kd-app-1"));
    sim.intent(Intent::Suspend { project: test_project_id(), pane: PaneId(1) });
    let early = sim.intent(Intent::Resume { project: test_project_id(), pane: PaneId(1) });
    assert_eq!(sim.refusal(early), Some(Refusal::Busy));
    sim.drive();
    let resume = sim.intent(Intent::Resume { project: test_project_id(), pane: PaneId(1) });
    sim.drive();
    assert!(matches!(sim.answer(resume), Some(Answer::Accepted { .. })));
    assert!(!sim.state.world.panes[&PaneId(1)].suspended);
}

/// One operation on a project at a time: a restore asked while the archive
/// is under way hears «busy» — the project is marked archived only once it
/// is over, so it is not "nothing to restore" — and goes once it is.
#[test]
fn a_restore_while_the_archive_is_under_way_hears_busy_and_goes_once_it_is_over() {
    let mut sim = Sim::booted();
    sim.appear(LaunchOwner::Pane { pane: PaneId(1) }, None, Some("/wt/kd-app-1"));
    sim.intent(Intent::Archive { project: test_project_id() });
    sim.write_journals();
    let early = sim.intent(Intent::Restore { project: test_project_id() });
    assert_eq!(sim.refusal(early), Some(Refusal::Busy));
    sim.drive();
    let restore = sim.intent(Intent::Restore { project: test_project_id() });
    sim.drive();
    assert!(matches!(sim.answer(restore), Some(Answer::Accepted { .. })));
    assert!(!sim.state.world.projects[&test_project_id()].archived);
}

/// A project a confirmed close is ending is not archived on its way out.
#[test]
fn an_archive_of_a_project_a_close_is_ending_hears_already_closing() {
    let mut sim = Sim::booted();
    sim.close(Intent::CloseProject { project: test_project_id(), consent: Consent::default() });
    let archive = sim.intent(Intent::Archive { project: test_project_id() });
    assert_eq!(sim.refusal(archive), Some(Refusal::AlreadyClosing));
}

/// A folder a team of ANOTHER project still works in is not offered: a
/// path is one place on disk, whoever's project it is.
#[test]
fn a_folder_a_team_of_another_project_works_in_is_not_offered() {
    let mut facts = deck();
    let (other, _) = beside_another_and_a_twin(&mut facts);
    let index = facts.projects.iter().position(|project_record| project_record.id == other).unwrap();
    facts.projects[index].teams.push(TeamFacts { common: None, id: team("b"), at: TeamAtFacts::Attached { cwd: Dir::new("/wt/kd-app-1"), branch: Some("kd/app/1".into()) } });
    let mut sim = Sim::booted_with(facts, Vec::new());
    sim.drive();
    assert!(shown(&sim, &disband("1", Consent::default())).folders.is_empty(), "team b keeps it");
}

/// Removing a checkout takes everything under it, so a team that stays
/// anywhere in it keeps it: in a subfolder, or under another spelling of the
/// same path — a Mac's disk tells no case apart.
#[test]
fn a_folder_with_a_staying_team_anywhere_in_it_is_not_offered() {
    let offered = |at: TeamAt| {
        let mut sim = Sim::booted();
        sim.state.world.teams.insert(team("b"), crate::domain::world::Team { project: test_project_id(), at, common: None });
        !shown(&sim, &disband("1", Consent::default())).folders.is_empty()
    };
    let attached = |cwd: &str| TeamAt::Attached { cwd: Dir::new(cwd), branch: None };
    let ticket = |path: &str| crate::domain::journal::Ticket { plan: None, birth: None, issue: None, repo: Dir::new("/repo"), path: Dir::new(path), branch: "b".into(), base: None };
    for held in ["/wt/kd-app-1", "/wt/kd-app-1/docs", "/WT/KD-app-1", "/wt/KD-app-1/docs"] {
        assert!(!offered(attached(held)), "{held}");
        assert!(!offered(TeamAt::Failed { ticket: ticket(held) }), "failed at {held}");
        assert!(!offered(TeamAt::Creating { op: OpId(99), ticket: ticket(held) }), "being made at {held}");
    }
    for beside in ["/wt/kd-app-10", "/wt"] {
        assert!(offered(attached(beside)), "{beside}");
    }
}

fn pause_checkout(sim: &mut Sim) -> Effect {
    for _ in 0..30 {
        sim.flush_journals();
        if let Some(clean) = sim.owed().into_iter().find(|e| matches!(e, Effect::Clean { how: Clean::Checkout { .. }, .. })) {
            return clean;
        }
        assert!(sim.round(), "checkout not scheduled");
    }
    panic!("checkout not reached");
}

#[test]
fn a_settled_git_failure_keeps_its_place_but_releases_the_project() {
    for intent in [Intent::Archive { project: test_project_id() }, close_project()] {
        for fork in [true, false] {
            let (mut sim, leaving) = if fork {
                let (mut sim, op, _) = fork_waiting_for_git();
                sim.send(Event::Created { op, result: Ok(birth()) });
                sim.drive_leaving(&|cmd| matches!(cmd, Cmd::Fork { .. }));
                sim.reply(|cmd| matches!(cmd, Cmd::Fork { .. }), Outcome::Rejected { why: why("failed") });
                sim.send(Event::HookEnded { op });
                (sim, team("f"))
            } else {
                let mut sim = Sim::booted();
                sim.close(disband("1", consent_for_team_1()));
                (sim, team("1"))
            };
            let Effect::Clean { op, how: Clean::Checkout { ticket, .. }, .. } = pause_checkout(&mut sim) else { unreachable!() };
            if fork {
                assert_eq!(super::queries::preview(&sim.state, &intent).refusal, Some(Refusal::Busy));
                let ask = sim.close(intent.clone());
                assert_eq!(sim.refusal(ask), Some(Refusal::Busy));
            }
            sim.drive_with(&failing(|how| match how {
                Clean::Checkout { .. } => !fork,
                Clean::BranchAt { .. } => fork,
                _ => false,
            }));
            let debt = sim.disk[&op].clone();
            assert!(sim.state.ops[&op].owed);
            assert_eq!(debt.done.contains(&Step::Checkout { path: ticket.path.clone() }), fork);
            assert!(!sim.state.world.teams.contains_key(&leaving));
            assert_eq!(super::queries::preview(&sim.state, &intent).refusal, None);
            let ask = sim.close(intent.clone());
            sim.drive();
            assert!(matches!(sim.answer(ask), Some(Answer::Accepted { .. })));
            assert_eq!(sim.state.world.projects.get(&test_project_id()).map(|row| row.archived), matches!(intent, Intent::Archive { .. }).then_some(true));
            if matches!(intent, Intent::Archive { .. }) {
                let restore = sim.intent(Intent::Restore { project: test_project_id() });
                sim.drive();
                assert!(matches!(sim.answer(restore), Some(Answer::Accepted { .. })));
                assert!(!sim.state.world.projects[&test_project_id()].archived);
            }
            assert_eq!(sim.disk, [(op, debt)].into());
            assert_eq!(sim.state.ops.len(), 1);
            let place = Place { path: ticket.path, branch: ticket.branch };
            assert_eq!(super::queries::check(&sim.state, &test_project_id(), "root", &place), Some(super::queries::PlaceHeld::Cleanup));
        }
    }
}

#[test]
fn a_dispatched_checkout_excludes_late_placements_until_its_own_answer() {
    let mut close = Sim::starting(root_facts());
    close.state.receipts[0].ticket.plan.as_mut().unwrap().destination = Dir::new("/physical/tree");
    close.close(disband("1", consent_for_team_1()));

    let (mut fork, op, mut ticket) = fork_waiting_for_git();
    fork.flush_journals();
    let mut restored = Sim::new(vec![fork.disk[&op].clone()]);
    ticket.birth = Some(birth());
    restored.state.receipts.push(crate::domain::journal::Receipt { op, project: test_project_id(), team: team("f"), ticket });
    let ask = restored.next_ask();
    restored.send(Event::Handshake { ask, deck: start_deck(), load: Load::Loaded, starts: Some(root_facts()) });

    for (mut sim, result) in [(close, Ok(())), (restored, Err("dirty".into()))] {
        sim.attach(elsewhere(), "other", "/other");
        sim.attach(elsewhere(), "free", "/free");
        let worker = pause_checkout(&mut sim);
        let Effect::Clean { op, slot, ref step, how: Clean::Checkout { ref ticket, .. }, .. } = worker else { unreachable!() };
        let physical = &ticket.plan.as_ref().unwrap().destination;
        let place = |sim: &mut Sim, path: &str, resolved: Option<Dir>| {
            let ask = sim.next_ask();
            let site = Site::Existing { cwd: Dir::new(path) };
            let intent = Intent::CreateTeam { project: elsewhere(), team: team("b"), site, draft: draft(), members: vec![] };
            sim.send(Event::Assigning { ask, intent, candidates: vec![], numbers: vec![], resolved });
            ask
        };
        let mut check = |path, resolved, reason| {
            let ask = place(&mut sim, path, resolved);
            assert_eq!(sim.refusal(ask), Some(reason));
        };
        check(ticket.path.as_str(), Some(physical.clone()), Refusal::LocationHeld);
        check("/alias", Some(Dir::new(&format!("{}/nested", physical.as_str()))), Refusal::LocationHeld);
        check("/parent", Some(Dir::new(physical.as_str().rsplit_once('/').unwrap().0)), Refusal::LocationHeld);
        check("/unknown", None, Refusal::Busy);
        let ask = place(&mut sim, "/other", Some(Dir::new("/other")));
        sim.apply(|cmd| matches!(cmd, Cmd::AddTeam { .. }));
        sim.save();
        assert!(matches!(sim.answer(ask), Some(Answer::Accepted { .. })));
        assert!(sim.owed().contains(&worker));

        let answer = Event::StepDone { slot, attempt: 0, op, step: step.clone(), result };
        sim.send(answer.clone());
        sim.drive();
        sim.send(answer);
        assert!(!sim.owed().contains(&worker));
        let ask = sim.intent(Intent::CreateTeam {
            project: elsewhere(), team: team("free"), site: Site::Existing { cwd: Dir::new("/free") }, draft: draft(), members: vec![],
        });
        sim.drive();
        assert!(matches!(sim.answer(ask), Some(Answer::Accepted { .. })));
    }
}

/// An agent seated on team r with the numbers the host drew: the pane it got.
fn seated_with(sim: &mut Sim, numbers: Vec<u64>) -> Result<PaneId, Option<Refusal>> {
    let before: Vec<PaneId> = sim.state.world.panes.keys().copied().collect();
    let ask = sim.next_ask();
    sim.send(Event::Assigning { ask, intent: seat("r"), candidates: Vec::new(), numbers, resolved: None });
    sim.drive();
    sim.state.world.panes.keys().find(|pane| !before.contains(pane)).copied().ok_or(sim.refusal(ask))
}

/// An id kept from before a restart — by a lead that comes back to its
/// conversation — names nobody, not the agent seated since.
#[test]
fn a_closed_panes_id_names_no_later_agent_after_a_restart() {
    let mut sim = Sim::booted();
    sim.close(close_agent(3));
    sim.drive();
    assert!(sim.disk.is_empty() && !sim.state.world.panes.contains_key(&PaneId(3)));

    let mut facts = deck();
    facts.projects[0].panes.retain(|pane| pane.id != PaneId(3));
    let mut sim = Sim::booted_with(facts, Vec::new());
    sim.drive();
    let newcomer = seated_with(&mut sim, vec![845_120_773_906]).expect("seated");
    let stale = sim.intent(close_agent(3));
    sim.drive();
    assert_eq!(sim.refusal(stale), Some(Refusal::NotFound));
    assert!(sim.state.world.panes.contains_key(&newcomer), "the new agent stays");
}

/// A number that named a pane is passed over — one on the deck, one closed
/// in this launch, one only the journal knows — and with no other the agent
/// is refused, never counted in.
#[test]
fn a_drawn_number_that_named_a_pane_is_not_given() {
    let mut sim = Sim::booted();
    sim.close(close_agent(3));
    sim.write_journals();
    let journal: Vec<Entry> = sim.disk.values().cloned().collect();
    assert_eq!(journal.len(), 1, "the close, not done yet");
    sim.drive();
    assert_eq!(seated_with(&mut sim, vec![1, 3, 77]), Ok(PaneId(77)));
    assert_eq!(seated_with(&mut sim, vec![1, 3, 77]), Err(Some(Refusal::Busy)));
    assert_eq!(seated_with(&mut sim, Vec::new()), Err(Some(Refusal::Busy)));

    let mut facts = deck();
    facts.projects[0].panes.retain(|pane| pane.id != PaneId(3));
    let mut sim = Sim::booted_with(facts, journal);
    sim.drive();
    assert_eq!(seated_with(&mut sim, vec![3, 78]), Ok(PaneId(78)), "the journal's");
}

/// A terminal of a plugin's keeps no folder: one anywhere under the checkout,
/// running or about to, is stopped and the checkout goes. The agents of a
/// team that settles there meanwhile are nobody's to stop, and keep it.
#[test]
fn a_plugins_terminal_under_a_checkout_goes_with_it_and_a_staying_teams_agent_does_not() {
    let docs = "/wt/kd-app-1/docs";
    let removed = |sim: &Sim| sim.cleaned.iter().any(|clean| matches!(clean, Clean::Checkout { .. }));
    let plugin = LaunchOwner::Plugin { plugin: "run".into(), project: test_project_id() };

    let mut sim = Sim::booted();
    let terminal = sim.appear(plugin.clone(), None, Some(docs));
    let ask = sim.next_ask();
    sim.send(Event::Lease { ask, lease: LeaseAsk::Launch { project: test_project_id(), owner: plugin.clone(), dir: Some(Dir::new(docs)) } });
    let Some(Answer::Leased { permit }) = sim.answer(ask) else { panic!() };
    let ask = sim.next_ask();
    sim.send(Event::Admit { ask, permit, owner: plugin.clone(), dir: Some(Dir::new(docs)) });
    let Some(Answer::Admitted { attempt }) = sim.answer(ask) else { panic!() };
    sim.close(disband("1", consent_for_team_1()));
    sim.drive();
    assert!(sim.state.sessions[&terminal].ended() && !sim.state.attempts.contains_key(&attempt) && removed(&sim), "{:?}", sim.cleaned);

    let mut sim = Sim::booted();
    sim.appear(LaunchOwner::Pane { pane: PaneId(1) }, None, Some("/wt/kd-app-1"));
    let terminal = sim.appear(plugin, None, Some(docs));
    sim.close(disband("1", consent_for_team_1()));
    sim.state.world.teams.insert(team("b"), crate::domain::world::Team { project: test_project_id(), at: TeamAt::Attached { cwd: Dir::new(docs), branch: None }, common: None });
    sim.state.world.panes.insert(PaneId(5), crate::domain::world::Pane { start: Some(Dir::new(docs)), project: test_project_id(), team: team("b"), remote: false, suspended: false });
    let agent = sim.appear(LaunchOwner::Pane { pane: PaneId(5) }, None, Some(docs));
    sim.drive();
    assert!(!sim.state.sessions[&agent].ended() && sim.state.sessions[&terminal].ended());
    assert!(!removed(&sim), "team b keeps the folder");
}

/// A project that is gone has nothing to end and nothing to delete.
#[test]
fn a_gone_project_offers_nothing() {
    let sim = Sim::booted();
    let gone = ProjectId("ws-gone".into());
    let offer = shown(&sim, &Intent::CloseProject { project: gone, consent: Consent::default() });
    assert!(offer.stops.is_empty() && offer.folders.is_empty());
}

/// The step results of a world where the cleanup steps `fails` names fail,
/// as a refusing git or a planting that would not go.
fn failing(fails: impl Fn(&Clean) -> bool) -> impl Fn(&Clean) -> Result<(), CleanError> {
    move |how| if fails(how) { Err("refused".into()) } else { Ok(()) }
}

/// Taking the plantings back comes first, but a failure there does not keep
/// the checkout: it is removed all the same, and the failed step stays owed.
#[test]
fn a_checkout_is_removed_even_when_taking_its_plantings_back_failed() {
    let mut sim = Sim::booted();
    sim.close(disband("1", consent_for_team_1()));
    sim.drive_with(&failing(|how| matches!(how, Clean::Disarm { .. })));
    assert!(!sim.cleaned.iter().any(|how| matches!(how, Clean::Disarm { .. })), "the planting stayed");
    assert!(sim.cleaned.iter().any(|c| matches!(c, Clean::Checkout { ticket, .. } if ticket.path == Dir::new("/wt/kd-app-1"))), "{:?}", sim.cleaned);
    let op = sim.state.ops.values().next().expect("owed, not done");
    assert!(op.owed, "the failed step is owed to the next launch");
}

/// A removal that fails holds its own operation for the next launch, and
/// nothing else: a later teardown elsewhere runs to its end.
#[test]
fn a_failed_removal_does_not_hold_up_another_teardown() {
    let mut sim = Sim::booted();
    sim.close(disband("1", consent_for_team_1()));
    sim.drive_with(&failing(|how| matches!(how, Clean::Checkout { .. })));
    assert_eq!(sim.state.ops.len(), 1, "the failed one waits");
    let suspend = sim.intent(Intent::Suspend { project: test_project_id(), pane: PaneId(3) });
    sim.drive();
    assert!(matches!(sim.answer(suspend), Some(Answer::Accepted { .. })));
    assert_eq!(sim.state.ops.len(), 1, "the other one ended: {:?}", sim.state.ops);
    assert!(sim.state.world.panes[&PaneId(3)].suspended);
}

#[test]
fn a_close_without_consent_deletes_no_folder() {
    let mut sim = Sim::booted();
    let ask = sim.close(disband("1", Consent::default()));
    sim.drive();
    assert!(matches!(sim.answer(ask), Some(Answer::Accepted { .. })));
    assert!(
        !sim.cleaned.iter().any(|clean| matches!(clean, Clean::Checkout { .. } | Clean::BranchAt { .. })),
        "the folder and its branch stay: {:?}",
        sim.cleaned
    );
}

#[test]
fn a_creation_git_refused_is_failed_with_retry_and_the_retry_makes_it() {
    let mut sim = Sim::booted();
    sim.intent(Intent::CreateTeam { project: test_project_id(), team: team("n"), site: Site::New { place: None, base: None, source: from_root() }, draft: draft(), members: vec![] });
    for _ in 0..3 {
        sim.write_journals();
        for effect in sim.owed() {
            if let Effect::Probe { op, path, .. } = effect {
                sim.send(planned(op, path, false));
            }
        }
        sim.apply(|_| true);
        sim.save();
    }
    let op = *sim.state.ops.keys().next().unwrap();
    sim.send(Event::Created { op, result: Err(CreateError::Refused("a branch of that name exists".into())) });
    assert!(
        sim.warnings().iter().any(|warning| matches!(warning, Warning::WorktreeNotCreated { op: failed, reason, .. } if *failed == op && reason == "a branch of that name exists")),
        "{:?}",
        sim.warnings()
    );
    sim.drive();
    assert!(sim.carried.iter().any(|cmd| matches!(cmd, Cmd::FailTeam { .. })));
    assert!(!sim.carried.iter().any(|cmd| matches!(cmd, Cmd::SettleTeam { .. })), "no fallback to another folder: {:?}", sim.carried);
    assert_eq!(snapshot(&sim.state).teams[&team("n")], TeamPhase::Failed);
    assert_eq!(snapshot(&sim.state).gates[&team("n")].retry, None);
    let retry = sim.intent(Intent::Retry { project: test_project_id(), team: team("n") });
    sim.drive();
    assert!(matches!(sim.answer(retry), Some(Answer::Accepted { .. })));
    assert_eq!(snapshot(&sim.state).teams[&team("n")], TeamPhase::Live);
}

mod planting;
mod team_controls;
mod folders;
mod tree_source;
mod team_move;
mod reload;
mod roster;
mod restart;
mod stop;

#[test]
fn a_planting_lease_is_granted_on_a_live_folder_and_refused_on_one_a_close_holds() {
    let mut sim = Sim::booted();
    let arm = |sim: &mut Sim| {
        let ask = sim.next_ask();
        sim.send(Event::Lease { ask, lease: LeaseAsk::Arm { project: test_project_id(), dir: Dir::new("/wt/kd-app-1") } });
        sim.answer(ask).expect("an answer")
    };
    assert!(matches!(arm(&mut sim), Answer::Leased { .. }));
    sim.close(disband("1", consent_for_team_1()));
    assert_eq!(arm(&mut sim), Answer::refused(Refusal::TargetLeaving));
}

#[test]
fn a_remote_pane_launches_with_no_folder_and_its_close_completes() {
    let mut facts = deck();
    facts.projects[0].panes.push(PaneFacts { start: None, id: PaneId(4), team: team("r"), remote: true, suspended: false });
    let mut sim = Sim::booted_with(facts, Vec::new());
    sim.drive();
    let owner = LaunchOwner::Remote { pane: PaneId(4) };
    let ask = sim.next_ask();
    sim.send(Event::Lease { ask, lease: LeaseAsk::Launch { project: test_project_id(), owner: owner.clone(), dir: None } });
    let Some(Answer::Leased { permit }) = sim.answer(ask) else { panic!("{:?}", sim.answer(ask)) };
    let ask = sim.next_ask();
    sim.send(Event::Admit { ask, permit, owner: owner.clone(), dir: None });
    assert!(matches!(sim.answer(ask), Some(Answer::Admitted { .. })));
    let close = sim.close(close_agent(4));
    sim.drive();
    assert!(matches!(sim.answer(close), Some(Answer::Accepted { .. })));
    assert!(!sim.state.world.panes.contains_key(&PaneId(4)));
}

/// The late plan of a disband: a fork begun before the disband lands its
/// pane — the close waits for it, as for a seat — and the close then takes
/// that pane: its plan is retired, its mail forgotten, and nothing of it
/// outlives the team.
#[test]
fn a_fork_whose_plan_lands_during_its_teams_disband_leaves_with_the_team() {
    let (mut sim, _ask, op) = forking();
    let close = sim.close(disband("r", Consent::default()));
    assert_eq!(sim.refusal(close), None);
    let forked = PaneId(4);
    assert!(shown(&sim, &disband("r", Consent::default())).stops.contains(&forked), "the dialog counted the pane still landing");
    // The plan lands late.
    sim.apply(|cmd| matches!(cmd, Cmd::Fork { .. }));
    sim.send(Event::HookEnded { op });
    sim.drive();
    assert!(matches!(sim.answer(close), Some(Answer::Accepted { .. })));
    let at = |wanted: &Cmd| sim.carried.iter().position(|cmd| cmd == wanted);
    let added = at(&Cmd::AddPane { start: None, assignment_uuid: None, project: test_project_id(), team: team("r"), pane: forked, draft: draft() }).expect("the fork landed first");
    let retired = at(&Cmd::Retire { project: test_project_id(), pane: forked, expected_open: None }).expect("its plan is retired");
    assert!(added < retired);
    assert!(sim.carried.contains(&Cmd::ForgetPaneMail { project: test_project_id(), pane: forked }));
    assert!(!sim.state.world.panes.contains_key(&forked) && !sim.state.world.teams.contains_key(&team("r")));
    assert!(sim.state.forgotten.panes.contains(&forked));
}

/// A launch with no pane — a plugin's own process — and a planting read
/// where their project stands, and nothing else decides for them: a
/// closing project is leaving, one being archived is put away.
#[test]
fn a_launch_with_no_pane_and_a_planting_read_where_their_project_stands() {
    let asks = |sim: &mut Sim| -> Vec<Answer> {
        let leases = [
            LeaseAsk::Launch { project: test_project_id(), owner: LaunchOwner::Plugin { plugin: "run".into(), project: test_project_id() }, dir: Some(Dir::new("/repo")) },
            LeaseAsk::Arm { project: test_project_id(), dir: Dir::new("/repo") },
        ];
        leases
            .into_iter()
            .map(|lease| {
                let ask = sim.next_ask();
                sim.send(Event::Lease { ask, lease });
                sim.answer(ask).expect("an answer")
            })
            .collect()
    };
    let mut sim = Sim::booted();
    assert!(asks(&mut sim).iter().all(|answer| matches!(answer, Answer::Leased { .. })), "a live project");

    let mut sim = Sim::booted();
    sim.close(Intent::CloseProject { project: test_project_id(), consent: Consent::default() });
    assert_eq!(asks(&mut sim), vec![Answer::refused(Refusal::TargetLeaving); 2], "a closing project");

    let mut sim = Sim::booted();
    sim.intent(Intent::Archive { project: test_project_id() });
    assert_eq!(asks(&mut sim), vec![Answer::refused(Refusal::Archived); 2], "a project being archived");
}

/// A project both put away and being closed is leaving: its close is what
/// happens to it next, and every door says so, as the snapshot does.
#[test]
fn an_archived_project_being_closed_is_leaving_at_every_door() {
    let mut sim = Sim::booted();
    sim.intent(Intent::Archive { project: test_project_id() });
    sim.drive();
    assert!(sim.state.world.projects[&test_project_id()].archived);
    sim.close(Intent::CloseProject { project: test_project_id(), consent: Consent::default() });
    let shown = snapshot(&sim.state);
    assert_eq!(shown.projects[&test_project_id()], ProjectPhase::Closing);
    assert_eq!(shown.gates[&team("r")].add_member, Some(Refusal::TargetLeaving));
    let ask = sim.intent(Intent::CreateTeam { project: test_project_id(), team: team("n"), site: in_root(), draft: draft(), members: vec![] });
    assert_eq!(sim.refusal(ask), Some(Refusal::TargetLeaving));
}

/// A project being archived is put away for every intent alike: a
/// restart, a suspend, a resume and a start fresh hear Archived, as a seat
/// and a retry do. One reading of where the project stands — not the
/// flag an archive sets only once it is over, nor the archive's hold on the
/// pane.
#[test]
fn a_restart_a_suspend_a_resume_and_a_start_fresh_in_a_project_being_archived_hear_archived() {
    let intents = [
        ("a restart", Intent::Restart { project: test_project_id(), target: stale_restart(), pane: PaneId(1), mode: RestartMode::Resume }),
        ("a suspend", Intent::Suspend { project: test_project_id(), pane: PaneId(1) }),
        ("a resume", Intent::Resume { project: test_project_id(), pane: PaneId(2) }),
        ("a start fresh", Intent::Relocate { project: test_project_id(), pane: PaneId(1), to: team("1"), role: None }),
    ];
    for (what, intent) in intents {
        let mut sim = Sim::booted();
        sim.intent(Intent::Archive { project: test_project_id() });
        let ask = sim.intent(intent);
        assert_eq!(sim.refusal(ask), Some(Refusal::Archived), "{what}");
    }
}

#[test]
fn a_suspend_during_a_disband_is_refused_and_the_disband_still_stops_the_pane() {
    let mut sim = Sim::booted();
    let session = sim.appear(LaunchOwner::Pane { pane: PaneId(1) }, None, Some("/wt/kd-app-1"));
    sim.close(disband("1", Consent::default()));
    let suspend = sim.intent(Intent::Suspend { project: test_project_id(), pane: PaneId(1) });
    assert_eq!(sim.refusal(suspend), Some(Refusal::AlreadyClosing));
    for _ in 0..4 {
        sim.write_journals();
        sim.apply(|_| true);
        sim.save();
    }
    assert!(sim.owed().contains(&Effect::Stop { session }));
}

#[test]
fn a_run_launch_admitted_before_a_project_close_is_stopped_when_it_appears_and_none_is_leased_after() {
    let mut sim = Sim::booted();
    let owner = LaunchOwner::Plugin { plugin: "run".into(), project: test_project_id() };
    let lease = |sim: &mut Sim| {
        let ask = sim.next_ask();
        sim.send(Event::Lease { ask, lease: LeaseAsk::Launch { project: test_project_id(), owner: owner.clone(), dir: Some(Dir::new("/repo")) } });
        sim.answer(ask).expect("an answer")
    };
    let Answer::Leased { permit } = lease(&mut sim) else { panic!() };
    let ask = sim.next_ask();
    sim.send(Event::Admit { ask, permit, owner: owner.clone(), dir: Some(Dir::new("/repo")) });
    let Some(Answer::Admitted { attempt }) = sim.answer(ask) else { panic!() };
    sim.close(Intent::CloseProject { project: test_project_id(), consent: Consent::default() });
    for _ in 0..3 {
        sim.write_journals();
        sim.apply(|_| true);
        sim.save();
    }
    let op = *sim.state.ops.keys().next().unwrap();
    sim.send(Event::Cancelled { op, started: vec![attempt] });
    let session = sim.appear(owner.clone(), Some(attempt), Some("/repo"));
    assert!(sim.owed().contains(&Effect::Stop { session }), "the late Run is stopped");
    sim.drive();
    assert!(matches!(lease(&mut sim), Answer::Refused { .. }), "nothing launches in a closed project");
}

// ------------------------------------------------------- the wire, for TS

/// One of every refusal. A new kind fails to compile here until it has its
/// example — and so, through the TS contract test, its words.
fn every_refusal() -> Vec<Refusal> {
    let every = vec![
        Refusal::AlreadyClosing,
        Refusal::Busy,
        Refusal::NotFound,
        Refusal::BarrierUp,
        Refusal::JournalUnavailable,
        Refusal::JournalStuck,
        Refusal::LocationHeld,
        Refusal::TargetLeaving,
        Refusal::Archived,
        Refusal::ProjectNameRequired,
        Refusal::FolderUnavailable { path: "/missing".into() },
        Refusal::DuplicateFolder { path: "/duplicate".into() },
        Refusal::LinkedFolder { path: "/linked".into() },
        Refusal::ProjectChanged,
        Refusal::BlankCwd,
        Refusal::RelativeCwd,
        Refusal::DirectoryRequired,
        Refusal::AmbiguousDirectory { path: "/wt".into() },
        Refusal::MarkTooLong,
        Refusal::WorktreeNotCreated { path: "/wt/review".into(), reason: "no space".into() },
        Refusal::TeamNotMoved { path: "/wt/review".into() },
        Refusal::AlreadyUp,
        Refusal::CannotStop,
        Refusal::CannotSuspend,
        Refusal::AgentUnavailable,
        Refusal::Provisioning,
        Refusal::SessionsDown,
        Refusal::ForkStepExpired,
        Refusal::PlanExpired,
        Refusal::ForkUnfinished,
        Refusal::Changed,
        Refusal::Rejected { why: Why(json!({ "kind": "role", "why": "taken", "role": "lead" })) },
    ];
    for refusal in &every {
        match refusal {
            Refusal::AlreadyClosing
            | Refusal::Busy
            | Refusal::NotFound
            | Refusal::BarrierUp
            | Refusal::JournalUnavailable
            | Refusal::JournalStuck
            | Refusal::LocationHeld
            | Refusal::TargetLeaving
            | Refusal::Archived
            | Refusal::ProjectNameRequired
            | Refusal::FolderUnavailable { .. }
            | Refusal::DuplicateFolder { .. }
            | Refusal::LinkedFolder { .. }
            | Refusal::ProjectChanged
            | Refusal::BlankCwd
            | Refusal::RelativeCwd
            | Refusal::DirectoryRequired
            | Refusal::AmbiguousDirectory { .. }
            | Refusal::MarkTooLong
            | Refusal::WorktreeNotCreated { .. }
            | Refusal::TeamNotMoved { .. }
            | Refusal::AlreadyUp
            | Refusal::CannotStop
            | Refusal::CannotSuspend
            | Refusal::AgentUnavailable
            | Refusal::Provisioning
            | Refusal::SessionsDown
            | Refusal::ForkStepExpired
            | Refusal::PlanExpired
            | Refusal::ForkUnfinished
            | Refusal::Changed
            | Refusal::Rejected { .. } => {}
        }
    }
    every
}

/// One of every command, each under its owner.
fn every_due() -> Vec<Due> {
    let w = test_project_id;
    let p = PaneId;
    let every = vec![
        Cmd::AddProject { project: w(), draft: crate::domain::command::ProjectDraft {
            name: "app".into(), worktree_base_dir: None, folders: vec![plain("root", "/repo", None)],
        } },
        Cmd::ApplyProjectEdit { project: w(), instance: Some("i".into()), expected: Default::default(), target: Default::default() },
        Cmd::AddTeam {
            project: w(),
            team: team("n"),
            draft: draft(),
            place: crate::domain::command::TeamPlace::Attached {
                cwd: Dir::new("/repo"), branch: None,
                source: Some(crate::domain::command::TeamSource { folder_id: "root".into(), registration: None }),
            },
            members: vec![crate::domain::command::Member { assignment_uuid: Some(ASSIGNMENT.into()), pane: p(4), draft: draft() }],
        },
        Cmd::RetryTeam { project: w(), team: team("n") },
        Cmd::SettleTeam { project: w(), team: team("n"), cwd: Dir::new("/wt/kd-app-2"), branch: Some("kd/app/2".into()), source: None },
        Cmd::FailTeam { project: w(), team: team("n"), reason: "no space".into() },
        Cmd::AddPane { start: None, assignment_uuid: None, project: w(), team: team("1"), pane: p(5), draft: draft() },
        Cmd::AssignSeat { assignment_uuid: None, project: w(), pane: p(5), assignment: assignment(None) },
        Cmd::MovePane { assignment_uuid: None, project: w(), pane: p(5), to: team("r"), role: Some("reviewer".into()) },
        Cmd::RemovePane { project: w(), pane: p(5) },
        Cmd::RemoveTeam { project: w(), team: team("n") },
        Cmd::RemoveProject { project: w() },
        Cmd::MarkArchived { project: w(), panes: vec![p(1)], park: vec![] },
        Cmd::SettleArchive { project: w(), disarm_owed: true },
        Cmd::ClearArchived { project: w() },
        Cmd::MarkStopped { project: w(), instance: "ws-a#1".into(), pane: p(1) },
        Cmd::MarkSuspended { project: w(), pane: p(1), put_back: false },
        Cmd::MarkSuspended { project: w(), pane: p(1), put_back: true },
        Cmd::ClearSuspended { project: w(), pane: p(1) },
        Cmd::SetWake {
            target: crate::domain::command::StartTarget { project: w(), instance: "ws-a#1".into(), pane: p(1), run: model::RunId(OpId(2)), input: 3 },
            edit: crate::domain::command::WakeEdit::BeginManual,
            expected: model::StartIdle::Parked,
            conversation: Some(SessionKey { agent: "cli-a".into(), session: "s-1".into() }),
        },
        Cmd::DeleteTeamTasks { project: w(), team: team("n") },
        Cmd::ForgetBoards { project: w() },
        Cmd::RetainTeams { teams: vec![team("1"), team("r")] },
        Cmd::ForgetPaneMail { project: w(), pane: p(5) },
        Cmd::RetainPanes { panes: vec![p(1), p(2)] },
        Cmd::Retire { project: w(), pane: p(2), expected_open: None },
        Cmd::RetireSeat { pane: p(2), terminal: SessionId(5), expected_open: CommandId { op: OpId(8), index: 0 }, activity: model::SeatActivity::Done },
        Cmd::ProbeDir {
            target: crate::domain::command::StartTarget { project: w(), instance: "ws-a#1".into(), pane: p(1), run: model::RunId(OpId(2)), input: 3 },
            dir: Dir::new("/wt/kd-app-1"),
        },
        Cmd::PreparePlan {
            target: crate::domain::command::StartTarget { project: w(), instance: "ws-a#1".into(), pane: p(1), run: model::RunId(OpId(2)), input: 3 },
            mode: crate::domain::command::PlanMode::Resume { source: SessionKey { agent: "cli-a".into(), session: "s-1".into() }, origin: model::WakeOrigin::Restore, retry: false },
            cwd: Dir::new("/wt/kd-app-1"),
        },
        Cmd::Measure {
            target: crate::domain::command::StartTarget { project: w(), instance: "ws-a#1".into(), pane: p(1), run: model::RunId(OpId(2)), input: 3 },
            plan: crate::domain::ids::CommandId { op: OpId(4), index: 0 },
            pass: crate::domain::command::Pass::After { permit: crate::domain::ids::PermitId(2) },
            epoch: 5,
        },
        Cmd::OpenPane {
            after_terminal: Some(keepdeck_lifecycle_api::SessionId(42)),
            target: crate::domain::command::StartTarget { project: w(), instance: "ws-a#1".into(), pane: p(1), run: model::RunId(OpId(2)), input: 3 },
            plan: crate::domain::ids::CommandId { op: OpId(4), index: 0 },
            mode: crate::domain::command::PlanMode::Fresh { choice: None },
            permit: crate::domain::ids::PermitId(2),
            owner: super::LaunchOwner::Pane { pane: p(1) },
            dir: Some(Dir::new("/wt/kd-app-1")),
            cols: 120,
            rows: 40,
            epoch: 5,
        },
        Cmd::Release { project: w(), pane: p(2), in_place: true, expected_open: None },
        Cmd::Retire { project: w(), pane: p(1), expected_open: Some(crate::domain::ids::CommandId { op: OpId(6), index: 0 }) },
        Cmd::Release { project: w(), pane: p(1), in_place: true, expected_open: Some(crate::domain::ids::CommandId { op: OpId(6), index: 0 }) },
        Cmd::ReadRegistry {
            target: crate::domain::command::StartTarget { project: w(), instance: "ws-a#1".into(), pane: p(1), run: model::RunId(OpId(2)), input: 3 },
            open: crate::domain::ids::CommandId { op: OpId(6), index: 0 },
            source: SessionKey { agent: "cli-a".into(), session: "s-1".into() },
        },
        Cmd::PrepareResume { start: None, project: w(), pane: p(2), source: SessionKey { agent: "cli-a".into(), session: "s-1".into() }, draft: draft() },
        Cmd::DropBuild { op: OpId(3) },
        Cmd::ReportBinding { project: w(), pane: p(6), op: OpId(3) },
        Cmd::WorktreeNotDeleted { project: w(), path: Dir::new("/wt/kd-app-1"), reason: "busy".into() },
        Cmd::WorktreeRecovery { project: w(), path: Dir::new("/wt/kd-app-1"), partial: false },
        Cmd::Fork { project: w(), pane: p(1), source: SessionKey { agent: "cli-a".into(), session: "s-1".into() }, cwd: Dir::new("/repo"), draft: draft() },
        Cmd::ReleasePlugins { project: w() },
        Cmd::IdentifyAssignments { assignments: BTreeMap::from([(p(1), ASSIGNMENT.into())]) },
        Cmd::BeginFresh { change: Box::new(crate::domain::command::FreshStart {
            target: crate::domain::command::StartTarget { project: w(), instance: "ws-a#1".into(), pane: p(1), run: model::RunId(OpId(2)), input: 3 },
            team: team("1"), assignment_uuid: Some(ASSIGNMENT.into()), expected: model::StartIdle::Parked,
            conversation: Some(SessionKey { agent: "cli-a".into(), session: "s-1".into() }),
            from: Dir::new("/old"), cwd: Dir::new("/repo"), branch: None,
        }) },
        Cmd::ChangeFolder {
            moved_teams: None,
            project: w(), instance: Some("i".into()), folder_id: "root".into(),
            expected: vec![plain("root", "/repo", None)],
            target: vec![crate::domain::world::ProjectFolder {
                id: "replacement".into(), path: Dir::new("/replacement"), common: None, identity: None, git_identity: None, session_origins: None,
            }],
        },
        Cmd::DetachFolder {
            project: w(), instance: Some("i".into()), folder_id: "notes".into(),
            expected: vec![plain("root", "/repo", None),
                crate::domain::world::ProjectFolder {
                    id: "notes".into(), path: Dir::new("/notes"), common: None, identity: None, git_identity: None, session_origins: None,
                }],
        },
        Cmd::AddFolder {
            project: w(), instance: Some("i".into()),
            expected: vec![plain("root", "/repo", None)],
            folder: Box::new(crate::domain::world::ProjectFolder {
                id: "notes".into(), path: Dir::new("/notes"), common: None, identity: None, git_identity: None, session_origins: None,
            }),
        },
        Cmd::ChangeTeamTarget {
            project: w(), team: team("1"),
            place: crate::domain::command::TeamPlace::Checking { folder_id: "root".into(), instance: "i".into(), attach: None, replay: None },
            previous: Box::new(queries::PreviousTeamTarget { cwd: Dir::new("/wt/kd-app-1"), branch: Some("kd/app/1".into()), generation: 1 }),
        },
        Cmd::MoveTeam {
            project: w(), team: team("1"),
            from: Box::new(crate::domain::command::TeamDestination {
                cwd: Dir::new("/repo"), branch: None,
                source: Some(crate::domain::command::TeamSource { folder_id: "root".into(), registration: None }),
            }),
            to: Box::new(crate::domain::command::TeamDestination {
                cwd: Dir::new("/wt/review"), branch: Some("review".into()),
                source: Some(crate::domain::command::TeamSource {
                    folder_id: "k0".into(),
                    registration: Some(crate::domain::doors::LinkedKey { checkout: "1:3".into(), admin: "1:4".into() }),
                }),
            }),
        },
    ];
    for cmd in &every {
        match cmd {
            Cmd::AddProject { .. }
            | Cmd::AddFolder { .. }
            | Cmd::DetachFolder { .. }
            | Cmd::ChangeFolder { .. }
            | Cmd::ApplyProjectEdit { .. }
            | Cmd::AddTeam { .. }
            | Cmd::ChangeTeamTarget { .. }
            | Cmd::MoveTeam { .. }
            | Cmd::RetryTeam { .. }
            | Cmd::SettleTeam { .. }
            | Cmd::FailTeam { .. }
            | Cmd::AddPane { .. }
            | Cmd::MovePane { .. }
            | Cmd::AssignSeat { .. }
            | Cmd::IdentifyAssignments { .. }
            | Cmd::RemovePane { .. }
            | Cmd::RemoveTeam { .. }
            | Cmd::RemoveProject { .. }
            | Cmd::MarkArchived { .. }
            | Cmd::SettleArchive { .. }
            | Cmd::ClearArchived { .. }
            | Cmd::MarkStopped { .. }
            | Cmd::MarkSuspended { .. }
            | Cmd::ClearSuspended { .. }
            | Cmd::BeginFresh { .. }
            | Cmd::SetWake { .. }
            | Cmd::DeleteTeamTasks { .. }
            | Cmd::ForgetBoards { .. }
            | Cmd::RetainTeams { .. }
            | Cmd::ForgetPaneMail { .. }
            | Cmd::RetainPanes { .. }
            | Cmd::Retire { .. }
            | Cmd::RetireSeat { .. }
            | Cmd::ProbeDir { .. }
            | Cmd::PreparePlan { .. }
            | Cmd::Measure { .. }
            | Cmd::OpenPane { .. }
            | Cmd::Release { .. }
            | Cmd::ReadRegistry { .. }
            | Cmd::PrepareResume { .. }
            | Cmd::DropBuild { .. }
            | Cmd::ReportBinding { .. }
            | Cmd::ReleasePlugins { .. }
            | Cmd::WorktreeNotDeleted { .. }
            | Cmd::WorktreeRecovery { .. }
            | Cmd::Fork { .. } => {}
        }
    }
    every
        .into_iter()
        .enumerate()
        .map(|(index, cmd)| Due { id: crate::domain::ids::CommandId { op: OpId(1), index: index as u32 }, owner: cmd.owner(), cmd })
        .collect()
}

/// What Rust sends TS, one of every kind, written beside the exported types
/// as a typed module: TS compiles each example against its type, and the
/// contract tests handle each as it arrives here.
#[test]
fn the_wire_examples_are_written_beside_the_exported_types() {
    let mut sim = Sim::booted();
    sim.intent(close_agent(2));
    sim.round();
    let versioned = super::snapshot::Versioned { version: 7, snapshot: snapshot(&sim.state) };
    assert!(!versioned.snapshot.commands.is_empty(), "the example carries commands owed");
    let answers = vec![
        Answer::Accepted { op: OpId(9), minted: model::Minted { project: None, team: Some(team("n")), panes: vec![PaneId(4)] } },
        Answer::Leased { permit: crate::domain::ids::PermitId(2) },
        Answer::Admitted { attempt: crate::domain::ids::AttemptId(3) },
        Answer::Booted { finishing: vec![OpId(1)] },
        Answer::PageActivated { page: 2, revision: Revision(80) },
        Answer::ExitObserved { action: model::ExitAction::Handled },
        Answer::ExitObserved { action: model::ExitAction::Leave },
    ];
    let mut replies: Vec<model::Reply> = answers.into_iter().map(|answer| model::Reply::Answered { answer }).collect();
    replies.extend(every_refusal().into_iter().map(|refusal| model::Reply::Answered { answer: Answer::Refused { refusal } }));
    replies.push(model::Reply::Unavailable);
    replies.push(model::Reply::Unknown);
    let outcomes = vec![
        Outcome::Applied { revision: Some(Revision(4)) },
        Outcome::Seated { revision: Some(Revision(5)), panes: vec![PaneId(4), PaneId(6)], remote: vec![] },
        Outcome::Unchanged { revision: None },
        Outcome::Rejected { why: Why(json!({ "kind": "role", "why": "taken", "role": "lead" })) },
        Outcome::Forked { discard: Discard { plugin: "keepdeck.cli-a".into(), once_started: vec!["/kd/spec.json".into()], if_never_started: vec!["/store/fork.jsonl".into()] } },
        Outcome::Start { result: crate::domain::command::StartResult::Probed { result: crate::domain::command::ProbeResult::Missing } },
        Outcome::Start { result: crate::domain::command::StartResult::Prepared { result: crate::domain::command::PlanResult::Ready { plan: crate::domain::ids::CommandId { op: OpId(9), index: 0 } } } },
        Outcome::Start { result: crate::domain::command::StartResult::Prepared { result: crate::domain::command::PlanResult::Failed } },
        Outcome::Start { result: crate::domain::command::StartResult::Stale { seq: 4 } },
        Outcome::Start { result: crate::domain::command::StartResult::Measured { result: crate::domain::command::MeasureResult::Grid { cols: 120, rows: 40, epoch: 5 } } },
        Outcome::Start {
            result: crate::domain::command::StartResult::Measured {
                result: crate::domain::command::MeasureResult::NotYet { missing: crate::domain::command::Missing::Cell, epoch: 5 },
            },
        },
        Outcome::Start {
            result: crate::domain::command::StartResult::Measured {
                result: crate::domain::command::MeasureResult::Fault { code: crate::domain::command::MeasureFault::Claimed, epoch: 5 },
            },
        },
        Outcome::Start { result: crate::domain::command::StartResult::HandedOff { open: crate::domain::ids::CommandId { op: OpId(9), index: 0 } } },
        Outcome::Start { result: crate::domain::command::StartResult::Registry { result: crate::domain::command::RegistryResult::Live } },
        Outcome::Start { result: crate::domain::command::StartResult::Registry { result: crate::domain::command::RegistryResult::NoRegistry } },
    ];
    // Rust's own verdicts on sources against a forgotten set — the page's
    // one accessor must agree with each.
    let forgotten = Forgotten {
        projects: [ProjectId("ws-gone".into())].into(),
        teams: [team("gone")].into(),
        panes: [PaneId(9)].into(),
    };
    let sources = [
        ("ws-gone", None, None),
        ("ws-a", Some("team-gone"), None),
        ("ws-a", Some("team-1"), Some("pane-9")),
        ("ws-a", Some("team-1"), Some("pane-1")),
        ("ws-a", None, Some("pane-1")),
        ("ws-a", None, None),
    ];
    let verdicts: Vec<serde_json::Value> = sources
        .iter()
        .map(|&(project, team_id, pane)| {
            let team_id = team_id.map(|t| TeamId(t.into()));
            let pane_id = pane.and_then(PaneId::parse);
            let verdict = forgotten.source(&ProjectId(project.into()), team_id.as_ref(), pane_id.as_ref());
            json!({ "source": { "projectId": project, "team": team_id.map(|t| t.0), "pane": pane }, "forgotten": verdict })
        })
        .collect();
    let typed = |name: &str, ty: &str, value: serde_json::Value| {
        format!("export const {name}: {ty} = {};\n", serde_json::to_string_pretty(&value).unwrap())
    };
    let text = [
        "// Written by the lifecycle crate's test `the_wire_examples_are_written_beside_the_exported_types`. Do not edit.\n".to_string(),
        "import type { Due } from \"./Due\";\nimport type { Forgotten } from \"./Forgotten\";\nimport type { Outcome } from \"./Outcome\";\nimport type { Refusal } from \"./Refusal\";\nimport type { Reply } from \"./Reply\";\nimport type { StartProjection } from \"./StartProjection\";\nimport type { Versioned } from \"./Versioned\";\n".to_string(),
        typed("forgotten", "Forgotten", json!(forgotten)),
        typed(
            "verdicts",
            "{ source: { projectId: string; team: string | null; pane: string | null }; forgotten: boolean }[]",
            json!(verdicts),
        ),
        typed("refusals", "Refusal[]", json!(every_refusal())),
        typed("replies", "Reply[]", json!(replies)),
        typed("outcomes", "Outcome[]", json!(outcomes)),
        typed("dues", "Due[]", json!(every_due())),
        typed("versioned", "Versioned", json!(versioned)),
        typed("starts", "StartProjection", json!(shown_starts())),
    ]
    .join("\n");
    let dir = std::path::PathBuf::from(std::env::var("TS_RS_EXPORT_DIR").expect("set by .cargo/config.toml")).join("lifecycle");
    let file = dir.join("examples.ts");
    if std::fs::read_to_string(&file).ok().as_deref() != Some(text.as_str()) {
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&file, text).unwrap();
    }
}

// ------------------------------------------------------------ bringing panes up

use super::start::{Cause, Debt, Hold, Launch, Slot, Stage, StartFacts, StartPane, WakeFailure};
use crate::domain::command::{MeasureFault, MeasureResult, Missing, Pass, PlanMode, PlanResult, ProbeResult, StartResult, WakeEdit};
use crate::domain::ids::PermitId;
use keepdeck_lifecycle_api::ModelChoice;
use crate::domain::model::{RunId, StartIdle, WakeFrom, WakeOrigin};

/// A pane of the fixture deck as the page has it: in its team's folder,
/// nothing about it under way.
fn start_pane(team_name: &str, cwd: &str) -> StartPane {
    StartPane {
        assignment_uuid: None,
        project: test_project_id(),
        instance: "ws-a#1".into(),
        team: team(team_name),
        agent: "cli-a".into(),
        available: true,
        supports_resume: true,
        remote: false,
        cwd: Some(Dir::new(cwd)),
        idle: StartIdle::Ready,
        conversation: None,
        bound: false,
        choice: None,
        input: 1,
        size_epoch: 1,
        plan: None,
        slot: Slot::Empty,
    }
}

/// The fixture deck's panes as the page has them, everything read and its
/// project off screen: nothing comes up that is not owed its start.
fn start_facts() -> StartFacts {
    StartFacts {
        seq: 1,
        deck_rev: Revision(0),
        active: Some(elsewhere()),
        catalog_ready: true,
        context_ready: true,
        projects: BTreeMap::new(),
        panes: BTreeMap::from([
            (PaneId(1), start_pane("1", "/wt/kd-app-1")),
            (PaneId(2), start_pane("1", "/wt/kd-app-1")),
            (PaneId(3), start_pane("r", "/repo")),
        ]),
    }
}

const ASSIGNMENT: &str = "1b7ac324-a0a5-4bdd-8780-68dd358f8e3f";

fn with_assignments(facts: StartFacts, candidates: Vec<String>) -> Sim {
    let mut sim = Sim::new(Vec::new());
    let ask = sim.next_ask();
    let event = PageEvent::Handshake { ask, bindings: None, deck: deck(), load: Load::Loaded, starts: Some(facts), candidates, roster: None };
    sim.send(Event::Page { page: 0, event });
    sim
}

#[test]
fn assignment_uuid_backfills_once_and_waits_for_matching_saved_facts() {
    let mut facts = start_facts();
    let pane = PaneId(1);
    let ids = [ASSIGNMENT, "b58230e2-459b-4f4a-b8a0-c5e60738d451", "88a787ab-c052-4a51-8a8a-33b98ba69b9c"];
    let mut sim = with_assignments(facts.clone(), ids.map(String::from).to_vec());
    let due = sim.pending_matching(|cmd| matches!(cmd, Cmd::IdentifyAssignments { .. }));
    assert_eq!(due.len(), 1);
    let Cmd::IdentifyAssignments { assignments } = &due[0].cmd else { unreachable!() };
    assert_eq!(assignments.len(), 3);
    for (id, uuid) in assignments {
        facts.panes.get_mut(id).unwrap().assignment_uuid = Some(uuid.clone());
    }
    let revision = Revision(2);
    sim.send(Event::Answered { id: due[0].id, outcome: Outcome::Applied { revision: Some(revision) } });
    facts.seq += 1;
    facts.deck_rev = revision;
    sim.send(Event::StartFacts { facts: facts.clone() });
    assert_eq!(sim.state.assignment_uuid(pane), None);
    sim.send(Event::DeckSaved { revision });
    assert_eq!(sim.state.assignment_uuid(pane), Some(ASSIGNMENT));

    let mut restored = with_assignments(facts.clone(), Vec::new());
    assert!(restored.pending_matching(|cmd| matches!(cmd, Cmd::IdentifyAssignments { .. })).is_empty());
    assert_eq!(restored.state.assignment_uuid(pane), Some(ASSIGNMENT));
    facts.seq += 1;
    facts.panes.get_mut(&pane).unwrap().team = team("r");
    restored.send(Event::StartFacts { facts });
    assert_eq!(restored.state.assignment_uuid(pane), None);
}

#[test]
fn closing_a_project_releases_its_assignments_even_after_a_late_migration() {
    let mut facts = start_facts();
    facts.panes.get_mut(&PaneId(1)).unwrap().assignment_uuid = Some(ASSIGNMENT.into());
    let mut sim = with_assignments(facts, vec!["b58230e2-459b-4f4a-b8a0-c5e60738d451".into()]);
    let migration = sim.pending_matching(|cmd| matches!(cmd, Cmd::IdentifyAssignments { .. }));
    let mut receipt = Sent::new(migration[0].cmd.clone());
    receipt.outcome = Some(Outcome::Applied { revision: Some(Revision(1)) });
    assert_eq!(sim.state.assignment_uuid(PaneId(1)), Some(ASSIGNMENT));
    sim.drive();
    sim.close(close_project());
    sim.drive();
    assert!(sim.state.world.panes.is_empty());
    assert_eq!(sim.state.assignments, Default::default());
    sim.state.assignments.received(&receipt, &sim.state.world);
    assert_eq!(sim.state.assignments, Default::default());
}

#[test]
fn assignment_uuid_never_repairs_corrupt_or_duplicate_owners_as_missing() {
    let mut facts = start_facts();
    for (id, pane) in &mut facts.panes {
        pane.assignment_uuid = Some(if id.0 < 3 { ASSIGNMENT } else { "bad" }.into());
    }
    let sim = with_assignments(facts, vec![ASSIGNMENT.into()]);
    assert!(sim.pending_matching(|cmd| matches!(cmd, Cmd::IdentifyAssignments { .. })).is_empty());
    for id in 1..=3 {
        assert_eq!(sim.state.assignment_uuid(PaneId(id)), None);
    }
}

#[test]
fn assignment_uuid_survives_the_fork_hook_and_journal_round_trip() {
    let mut sim = Sim::booted();
    let ask = sim.next_ask();
    let numbers = sim.numbers();
        sim.send(Event::Assigning { ask, intent: fork_into("r"), candidates: vec![ASSIGNMENT.into()], numbers, resolved: None });
    sim.write_journals();
    let op = *sim.state.ops.keys().next().unwrap();
    sim.apply(|cmd| matches!(cmd, Cmd::Fork { .. }));
    sim.send(Event::HookEnded { op });
    sim.flush_journals();
    let entry = &sim.disk[&op];
    let restored: Entry = serde_json::from_slice(&serde_json::to_vec(entry).unwrap()).unwrap();
    assert!(restored.commands.iter().any(|sent| matches!(&sent.command.cmd,
        Cmd::AddPane { assignment_uuid: Some(uuid), .. } if uuid == ASSIGNMENT)));
}

#[test]
fn assignment_uuid_changes_only_when_the_new_seat_lands() {
    let next = "b58230e2-459b-4f4a-b8a0-c5e60738d451";
    for accepted in [false, true] {
        let mut facts = start_facts();
        let pane = facts.panes.get_mut(&PaneId(1)).unwrap();
        pane.assignment_uuid = Some(ASSIGNMENT.into());
        pane.idle = StartIdle::Parked;
        let mut sim = Sim::starting(facts);
        let ask = sim.next_ask();
        let numbers = sim.numbers();
        sim.send(Event::Assigning { ask, intent: assign(None), candidates: vec![next.into()], numbers, resolved: None });
        sim.drive_leaving(&assigning);
        if accepted {
            sim.apply(assigning);
            sim.save();
            assert_eq!(sim.state.assignment_uuid(PaneId(1)), None);
            sim.pane_facts(1, |pane| pane.assignment_uuid = Some(next.into()));
            assert_eq!(sim.state.assignment_uuid(PaneId(1)), Some(next));
        } else {
            sim.reply(assigning, Outcome::Rejected { why: why("role") });
            assert_eq!(sim.state.assignment_uuid(PaneId(1)), Some(ASSIGNMENT));
        }
    }
}

#[test]
fn assignment_uuid_is_in_the_same_command_on_retry_and_optional_in_old_records() {
    let mut sim = Sim::booted();
    let ask = sim.next_ask();
    let numbers = sim.numbers();
        sim.send(Event::Assigning { ask, intent: seat("1"), candidates: vec![ASSIGNMENT.into()], numbers, resolved: None });
    let due = sim.pending_matching(|cmd| matches!(cmd, Cmd::AddPane { .. })).pop().unwrap();
    let mut wire = serde_json::to_value(&due.cmd).unwrap();
    assert_eq!(wire["assignmentUuid"], ASSIGNMENT);
    assert_eq!(serde_json::from_value::<Cmd>(wire.clone()).unwrap(), due.cmd);
    wire.as_object_mut().unwrap().remove("assignmentUuid");
    assert!(matches!(serde_json::from_value::<Cmd>(wire).unwrap(), Cmd::AddPane { start: None, assignment_uuid: None, .. }));
}

#[test]
fn start_facts_without_project_roots_identify_no_checkout() {
    let mut wire = serde_json::to_value(start_facts()).unwrap();
    wire.as_object_mut().unwrap().remove("projects");
    let facts: StartFacts = serde_json::from_value(wire).unwrap();
    assert!(facts.projects.is_empty());
    assert_eq!(facts.panes.len(), 3);
}

fn restoring() -> StartIdle {
    StartIdle::Waking { origin: WakeOrigin::Restore, from: None }
}

/// A second project of the deck, with nothing in it: on screen, the
/// fixture's is off it.
fn elsewhere() -> ProjectId {
    ProjectId("ws-b".into())
}

/// The fixture deck, and the empty project beside it.
fn start_deck() -> DeckFacts {
    let mut facts = deck();
    facts.projects.push(ProjectFacts {
        folders: vec![plain("root", "/b", None)],
        mark: None,
        id: elsewhere(),
        name: "b".into(),
        worktree_base: None,
        archived: false,
        archiving: false,
        teams: vec![],
        panes: vec![],
    });
    facts
}

fn on_screen(facts: &mut StartFacts) {
    facts.active = Some(test_project_id());
}

fn conversation() -> SessionKey {
    SessionKey { agent: "cli-a".into(), session: "s-1".into() }
}

fn resumed_by(origin: WakeOrigin) -> PlanMode {
    PlanMode::Resume { source: conversation(), origin, retry: false }
}

fn is_probe(cmd: &Cmd) -> bool {
    matches!(cmd, Cmd::ProbeDir { .. })
}

fn is_plan(cmd: &Cmd) -> bool {
    matches!(cmd, Cmd::PreparePlan { .. })
}

/// A start's command for `pane`.
fn for_pane(cmd: &Cmd, pane: u64) -> bool {
    match cmd {
        Cmd::BeginFresh { change } => change.target.pane == PaneId(pane),
        Cmd::SetWake { target, .. }
        | Cmd::ProbeDir { target, .. }
        | Cmd::PreparePlan { target, .. }
        | Cmd::Measure { target, .. }
        | Cmd::OpenPane { target, .. }
        | Cmd::ReadRegistry { target, .. } => target.pane == PaneId(pane),
        _ => false,
    }
}

fn is_measure(cmd: &Cmd) -> bool {
    matches!(cmd, Cmd::Measure { .. })
}

fn is_open(cmd: &Cmd) -> bool {
    matches!(cmd, Cmd::OpenPane { .. })
}

fn measured(result: MeasureResult) -> Outcome {
    Outcome::Start { result: StartResult::Measured { result } }
}

fn grid(cols: u16, rows: u16, epoch: u32) -> Outcome {
    measured(MeasureResult::Grid { cols, rows, epoch })
}

fn probed(result: ProbeResult) -> Outcome {
    Outcome::Start { result: StartResult::Probed { result } }
}

fn prepared(result: PlanResult) -> Outcome {
    Outcome::Start { result: StartResult::Prepared { result } }
}

// These recovery tests exercise an already requested launch, including
// the older restore protocol. A marker alone can no longer request one.
fn owe_launch(sim: &mut Sim, panes: Vec<PaneId>) {
    let by = sim.state.mint_op();
    start::seated(&mut sim.state, by, panes, None);
}

/// Pane 1 coming back on screen by a restore, to its conversation.
fn restoring_on_screen() -> Sim {
    let mut sim = Sim::starting(start_facts());
    owe_launch(&mut sim, vec![PaneId(1)]);
    sim.facts(|facts| {
        on_screen(facts);
        let pane = facts.panes.get_mut(&PaneId(1)).expect("pane 1");
        pane.idle = restoring();
        pane.conversation = Some(conversation());
    });
    sim
}

fn wake(pane: u64) -> Intent {
    Intent::Wake { project: test_project_id(), pane: PaneId(pane) }
}

fn is_wake(cmd: &Cmd) -> bool {
    matches!(cmd, Cmd::SetWake { .. })
}

impl Sim {
    /// Booted with the page's first facts about its panes: the starts are on.
    fn starting(facts: StartFacts) -> Sim {
        Sim::starting_with(start_deck(), facts)
    }

    fn starting_with(deck: DeckFacts, facts: StartFacts) -> Sim {
        let mut sim = Sim::new(Vec::new());
        sim.state.receipts.push(owned(1));
        let ask = sim.next_ask();
        sim.send(Event::Handshake { ask, deck, load: Load::Loaded, starts: Some(facts) });
        sim.drive();
        sim.log.clear();
        sim
    }

    /// The page's next whole set: the last one as `change` leaves it, read
    /// at the deck's latest revision.
    fn facts(&mut self, change: impl FnOnce(&mut StartFacts)) {
        let mut facts = self.state.starts.facts.clone().expect("the starts are on");
        facts.seq += 1;
        facts.deck_rev = Revision(self.revision);
        change(&mut facts);
        self.send(Event::StartFacts { facts });
    }

    fn pane_facts(&mut self, pane: u64, change: impl FnOnce(&mut StartPane)) {
        self.facts(|facts| change(facts.panes.get_mut(&PaneId(pane)).expect("a pane of the facts")));
    }

    fn cause(&self, pane: u64) -> Cause {
        start::decide(&self.state, PaneId(pane)).cause
    }

    fn row(&self, pane: u64) -> Option<&start::StartRow> {
        self.state.starts.rows.get(&PaneId(pane))
    }

    fn stage(&self, pane: u64) -> Option<&Stage> {
        self.row(pane).map(|row| &row.stage)
    }

    /// The start's commands out for `pane`.
    fn steps(&self, pane: u64) -> Vec<Due> {
        self.pending_matching(|cmd| for_pane(cmd, pane))
    }
}

#[test]
fn the_starts_stay_off_without_facts_at_the_handshake_and_a_second_handshake_replaces_none() {
    let mut sim = Sim::booted();
    assert_eq!(sim.cause(1), Cause::Disabled);
    sim.send(Event::StartFacts { facts: start_facts() });
    assert_eq!(sim.state.starts.facts, None, "facts after a handshake that brought none are not taken");
    let ask = sim.next_ask();
    sim.send(Event::Handshake { ask, deck: deck(), load: Load::Loaded, starts: Some(start_facts()) });
    assert_eq!(sim.refusal(ask), Some(Refusal::Busy));
    assert_eq!(sim.state.starts.facts, None);

    let mut on = Sim::starting(start_facts());
    let ask = on.next_ask();
    on.send(Event::Handshake { ask, deck: deck(), load: Load::Loaded, starts: Some(StartFacts { seq: 9, active: None, ..start_facts() }) });
    assert_eq!(on.refusal(ask), Some(Refusal::Busy));
    assert_eq!(on.state.starts.facts, Some(start_facts()), "the first facts stand");
    assert_eq!(on.cause(1), Cause::Inactive);
}

#[test]
fn a_set_of_facts_no_newer_than_the_last_changes_nothing() {
    let mut sim = Sim::starting(start_facts());
    sim.facts(|facts| facts.catalog_ready = false);
    let taken = sim.state.clone();
    for seq in [1, 2] {
        sim.send(Event::StartFacts { facts: StartFacts { seq, ..start_facts() } });
        assert_eq!(sim.state, taken, "a set numbered {seq}");
    }
    assert_eq!(sim.cause(1), Cause::Catalog);
}

#[test]
fn a_seated_pane_is_owed_its_start_off_screen_whichever_comes_first_the_seat_or_the_facts() {
    for facts_first in [false, true] {
        let mut sim = Sim::starting(start_facts());
        let ask = sim.intent(seat("1"));
        // The page shows the pane from the revision that wrote it.
        let shown = |facts: &mut StartFacts| {
            facts.deck_rev = Revision(1);
            facts.panes.insert(PaneId(4), start_pane("1", "/wt/kd-app-1"));
        };
        if facts_first {
            sim.facts(shown);
            assert_eq!(sim.cause(4), Cause::Facts, "the world has not taken it yet");
        }
        sim.apply(|cmd| matches!(cmd, Cmd::AddPane { .. }));
        if !facts_first {
            assert_eq!(sim.cause(4), Cause::Facts, "the facts do not show it yet");
            sim.facts(shown);
        }
        assert_eq!(sim.row(4).map(|row| (row.run, row.debt)), Some((RunId(sim.accepted_op(ask)), Some(Debt::Seated))));
        assert!(matches!(&sim.steps(4)[..], [due] if matches!(due.cmd, Cmd::PreparePlan { mode: PlanMode::Fresh { choice: None }, .. })), "facts first: {facts_first}: its plan is asked for");
        assert!(sim.state.ops.contains_key(&sim.accepted_op(ask)), "the seat itself still waits for its save");
        assert_eq!(sim.cause(1), Cause::Inactive, "a pane owed nothing stays down off screen");
    }
}

#[test]
fn facts_read_before_the_revision_that_seated_a_pane_say_nothing_of_it_yet() {
    let mut sim = Sim::starting(start_facts());
    sim.intent(seat("1"));
    sim.apply(|cmd| matches!(cmd, Cmd::AddPane { .. }));
    sim.facts(|facts| {
        facts.deck_rev = Revision(0);
        facts.panes.insert(PaneId(4), start_pane("1", "/wt/kd-app-1"));
    });
    assert_eq!(sim.cause(4), Cause::Facts, "read before the seat");
    assert!(snapshot(&sim.state).operations.open.iter().all(|op| !matches!(sim.state.ops[op].kind, Kind::Start { .. })), "a wait is no operation");
    sim.facts(|_| {});
    assert!(matches!(&sim.steps(4)[..], [due] if is_plan(&due.cmd)), "from its revision on, before the deck is saved");
    assert_eq!(sim.row(4).and_then(|row| row.need_rev), None);
}

#[test]
fn a_checked_team_does_not_start_on_a_partial_seat_receipt() {
    let mut sim = Sim::starting(root_facts());
    let ask = sim.intent(Intent::CreateTeam { project: test_project_id(), team: team("n"), site: sim.checked_main("root", true), draft: draft(), members: vec![draft(), draft()] });
    let due = sim.pending_matching(|cmd| matches!(cmd, Cmd::AddTeam { .. })).pop().unwrap();
    sim.begin_team(due.id);
    sim.reply(|cmd| matches!(cmd, Cmd::AddTeam { .. }), Outcome::Seated { revision: Some(Revision(1)), panes: vec![PaneId(4)], remote: vec![] });
    sim.revision = 1;
    sim.facts(|facts| {
        for n in [4, 5] {
            facts.panes.insert(PaneId(n), start_pane("n", "/repo"));
        }
    });
    sim.save();
    assert_eq!(sim.answer(ask), None);
    assert!(sim.steps(4).is_empty() && sim.steps(5).is_empty());
    sim.reply(|cmd| matches!(cmd, Cmd::AddTeam { .. }), Outcome::Seated { revision: Some(Revision(1)), panes: vec![PaneId(4), PaneId(5)], remote: vec![] });
    sim.accepted_op(ask);
    for n in [4, 5] {
        assert!(matches!(&sim.steps(n)[..], [due] if is_plan(&due.cmd)));
    }
}

#[test]
fn a_seat_answered_with_a_stranger_a_double_or_no_seat_at_all_owes_no_start() {
    let seated = |panes: Vec<u64>| Outcome::Seated { revision: Some(Revision(1)), panes: panes.into_iter().map(PaneId).collect(), remote: vec![] };
    // (case, the answer, warned and refused whole, the world takes the pane)
    let cases = [
        ("a pane the seat did not add", seated(vec![4, 2]), true, false),
        ("its own pane twice", seated(vec![4, 4]), true, false),
        ("no pane", seated(vec![]), false, true),
        ("an older page's word", Outcome::Applied { revision: Some(Revision(1)) }, false, true),
        ("unchanged", Outcome::Unchanged { revision: Some(Revision(1)) }, false, true),
        ("a refusal", Outcome::Rejected { why: why("role") }, false, false),
    ];
    for (case, outcome, strayed, taken) in cases {
        let mut sim = Sim::starting(start_facts());
        let ask = sim.intent(seat("1"));
        sim.reply(|cmd| matches!(cmd, Cmd::AddPane { .. }), outcome);
        assert!(sim.state.starts.rows.is_empty(), "{case}");
        let warned = sim.warnings().iter().any(|warning| matches!(warning, Warning::SeatStrayed { .. }));
        assert_eq!(warned, strayed, "{case}");
        if strayed {
            assert!(matches!(sim.refusal(ask), Some(Refusal::Rejected { .. })), "{case}: refused whole");
        }
        assert_eq!(sim.state.world.panes.contains_key(&PaneId(4)), taken, "{case}");
    }
}

#[test]
fn a_seats_answer_to_a_command_that_seats_nobody_is_taken_for_a_refusal() {
    let mut sim = suspending_one();
    sim.drive();
    sim.intent(Intent::Resume { project: test_project_id(), pane: PaneId(1) });
    sim.reply(|cmd| matches!(cmd, Cmd::ClearSuspended { .. }), Outcome::Seated { revision: Some(Revision(9)), panes: vec![], remote: vec![] });
    assert!(sim.warnings().iter().any(|warning| matches!(warning, Warning::SeatStrayed { .. })));
    sim.drive();
    assert!(sim.state.world.panes[&PaneId(1)].suspended, "the resume reads refused");
    assert_eq!(sim.row(1), None);
}

#[test]
fn a_seats_answer_given_twice_is_taken_once() {
    let mut sim = Sim::starting(start_facts());
    sim.intent(seat("1"));
    let due = sim.pending_matching(|cmd| matches!(cmd, Cmd::AddPane { .. })).remove(0);
    let seated = Outcome::Seated { revision: Some(Revision(1)), panes: vec![PaneId(4)], remote: vec![] };
    sim.send(Event::Answered { id: due.id, outcome: seated.clone() });
    let taken = sim.state.clone();
    sim.send(Event::Answered { id: due.id, outcome: seated });
    assert_eq!(sim.state, taken);
}

#[test]
fn an_archive_holds_its_panes_from_its_acceptance_before_they_are_marked() {
    let mut sim = Sim::starting(start_facts());
    sim.intent(Intent::Archive { project: test_project_id() });
    assert!(sim.pending_matching(|cmd| matches!(cmd, Cmd::MarkArchived { .. })).is_empty());
    assert_eq!(sim.cause(1), Cause::Archived);
}

#[test]
fn off_screen_a_pane_owed_nothing_waits_and_one_running_reads_running() {
    let mut sim = Sim::starting(start_facts());
    let slot = live(&mut sim, 2);
    sim.facts(|facts| {
        facts.active = Some(elsewhere());
        facts.panes.get_mut(&PaneId(2)).expect("pane 2").slot = slot;
    });
    assert_eq!(sim.cause(1), Cause::Inactive);
    assert_eq!(sim.cause(2), Cause::Running);
    sim.facts(on_screen);
    assert!(matches!(&sim.steps(1)[..], [due] if is_plan(&due.cmd)), "on screen, it is brought up");
    assert!(sim.steps(2).is_empty());
}

#[test]
fn no_agent_is_unavailable_before_the_catalog_is_read() {
    let mut sim = Sim::starting(start_facts());
    sim.facts(|facts| {
        facts.catalog_ready = false;
        facts.panes.get_mut(&PaneId(1)).expect("pane 1").available = false;
    });
    assert_eq!(sim.cause(1), Cause::Catalog);
    sim.facts(|facts| facts.catalog_ready = true);
    assert_eq!(sim.cause(1), Cause::AgentUnavailable);
}

#[test]
fn an_old_restore_marker_is_parked_without_starting_even_when_the_project_opens() {
    let mut sim = Sim::starting(start_facts());
    sim.facts(|facts| {
        facts.panes.get_mut(&PaneId(1)).expect("pane 1").idle = restoring();
    });
    let wakes = sim.pending_matching(is_wake);
    assert_eq!(wakes.len(), 1);
    assert!(
        matches!(&wakes[0].cmd, Cmd::SetWake { target, edit: WakeEdit::Park, expected, .. } if target.pane == PaneId(1) && *expected == restoring()),
        "{wakes:?}"
    );
    assert_eq!(sim.cause(1), Cause::InFlight);
    let next = sim.state.next;
    sim.facts(|_| {});
    assert_eq!((sim.pending_matching(is_wake).len(), sim.state.next), (1, next), "nothing asked again");
    sim.apply(is_wake);
    assert_eq!(sim.cause(1), Cause::Facts, "until the facts show it");
    assert!(snapshot(&sim.state).operations.open.is_empty(), "the step is over with its answer, saved or not");
    sim.pane_facts(1, |pane| pane.idle = StartIdle::Parked);
    assert_eq!(sim.cause(1), Cause::Parked);
    assert_eq!(sim.row(1), None, "nothing left once the facts show it");
    sim.facts(on_screen);
    assert_eq!(sim.cause(1), Cause::Parked);
    assert!(sim.steps(1).is_empty());
    assert!(!sim.warnings().contains(&Warning::NotSettled { rounds: 64 }));
}

#[test]
fn a_pane_asked_for_by_name_is_marked_asked_for_once_and_rises_off_screen() {
    let mut sim = Sim::starting(start_facts());
    sim.facts(|facts| {
        facts.active = Some(elsewhere());
        facts.panes.get_mut(&PaneId(1)).expect("pane 1").idle = StartIdle::Parked;
    });
    assert_eq!(sim.cause(1), Cause::Parked);
    let ask = sim.intent(wake(1));
    let step = sim.accepted_op(ask);
    let wakes = sim.pending_matching(is_wake);
    assert_eq!(wakes.len(), 1);
    assert_eq!(wakes[0].id.op, step, "the ask is told the step that marks it");
    assert!(matches!(&wakes[0].cmd, Cmd::SetWake { target, edit: WakeEdit::BeginManual, expected: StartIdle::Parked, .. } if target.run == RunId(step)));
    let again = sim.intent(wake(1));
    assert_eq!(sim.accepted_op(again), step, "asked again, it joins");
    sim.apply(is_wake);
    sim.save();
    sim.pane_facts(1, |pane| pane.idle = StartIdle::Waking { origin: WakeOrigin::Manual, from: Some(WakeFrom::Parked) });
    assert!(matches!(&sim.steps(1)[..], [due] if is_probe(&due.cmd)), "it rises: its folder is looked at");
    assert_eq!(sim.row(1).and_then(|row| row.debt), Some(Debt::Manual));
    assert!(sim.pending_matching(is_wake).is_empty(), "an explicit start stays requested");
}

#[test]
fn a_wake_after_a_legacy_restore_was_parked_marks_it_asked_for() {
    let mut sim = Sim::starting(start_facts());
    sim.pane_facts(1, |pane| pane.idle = restoring());
    sim.apply(is_wake);
    sim.pane_facts(1, |pane| pane.idle = StartIdle::Parked);
    assert_eq!(sim.cause(1), Cause::Parked);
    let ask = sim.intent(wake(1));
    let step = sim.accepted_op(ask);
    assert!(matches!(&sim.state.ops[&step].sent[0].cmd, Cmd::SetWake { edit: WakeEdit::BeginManual, expected, .. } if *expected == StartIdle::Parked));
}

#[test]
fn a_wake_the_deck_refused_is_dropped_and_not_asked_again_on_the_same_facts() {
    let mut sim = Sim::starting(start_facts());
    sim.pane_facts(1, |pane| pane.idle = StartIdle::Parked);
    sim.intent(wake(1));
    sim.reply(is_wake, Outcome::Rejected { why: why("changed") });
    assert_eq!(sim.row(1).map(|row| row.debt), Some(None));
    assert_eq!(sim.cause(1), Cause::Facts);
    assert!(sim.pending_matching(is_wake).is_empty(), "not asked again on the same facts");
    sim.facts(|_| {});
    assert_eq!(sim.cause(1), Cause::Parked);
    assert_eq!(sim.row(1), None);
}

#[test]
fn a_new_wake_is_not_held_by_the_refusal_the_last_one_met() {
    let mut sim = Sim::starting(start_facts());
    sim.pane_facts(1, |pane| pane.idle = StartIdle::Parked);
    let ask = sim.intent(wake(1));
    let first = sim.accepted_op(ask);
    sim.reply(is_wake, Outcome::Rejected { why: why("changed") });
    let ask = sim.intent(wake(1));
    let step = sim.accepted_op(ask);
    assert_ne!(step, first);
    let wakes = sim.pending_matching(is_wake);
    assert_eq!(wakes.len(), 1);
    assert!(matches!(&wakes[0].cmd, Cmd::SetWake { edit: WakeEdit::BeginManual, .. }) && wakes[0].id.op == step, "asked anew on the same facts: {wakes:?}");
    assert_eq!(sim.row(1).map(|row| (row.debt, row.wait_seq)), Some((Some(Debt::Manual), None)));
}

#[test]
fn a_wake_of_a_pane_whose_team_has_no_folder_is_refused_as_that() {
    // Put down, or never put down at all — a member made with the team.
    for idle in [StartIdle::Parked, StartIdle::Ready] {
        let mut deck = start_deck();
        deck.projects[0].teams.push(TeamFacts { common: None, id: team("p"), at: TeamAtFacts::Provisioning { repo: Some(Dir::new("/repo")), base: None, path: Dir::new("/wt/kd-app-5"), branch: Some("kd/app/5".into()) } });
        deck.projects[0].panes.push(pane_facts(4, "p"));
        let mut facts = start_facts();
        facts.panes.insert(PaneId(4), StartPane { idle: idle.clone(), cwd: None, ..start_pane("p", "/wt/kd-app-5") });
        let mut sim = Sim::new(Vec::new());
        let ask = sim.next_ask();
        sim.send(Event::Handshake { ask, deck, load: Load::Loaded, starts: Some(facts) });
        sim.drive();
        assert_eq!(snapshot(&sim.state).teams[&team("p")], TeamPhase::Failed, "{idle:?}: its making, cut short, waits for a Retry");
        assert_eq!(sim.cause(4), Cause::ProvisionFailed, "{idle:?}");
        assert!(!view(&sim, 4).expect("shown").actions.can_wake, "{idle:?}");
        let ask = sim.intent(wake(4));
        assert_eq!(sim.refusal(ask), Some(Refusal::Provisioning), "{idle:?}");
    }
}

#[test]
fn a_wake_asks_back_only_a_pane_that_is_down() {
    let mut sim = Sim::starting(start_facts());
    let ask = sim.intent(wake(1));
    assert_eq!(sim.refusal(ask), Some(Refusal::AlreadyUp), "a pane with no marker has nothing to wake");

    let mut off = Sim::booted();
    let ask = off.intent(wake(1));
    assert_eq!(off.refusal(ask), Some(Refusal::NotFound), "the older protocol wakes only what is suspended");
    off.intent(Intent::Suspend { project: test_project_id(), pane: PaneId(1) });
    off.drive();
    let ask = off.intent(wake(1));
    assert!(matches!(off.state.ops[&off.accepted_op(ask)].kind, Kind::Resume { .. }));
    assert!(off.state.starts.rows.is_empty());
}

#[test]
fn a_pane_being_suspended_waits_until_the_mark_is_on_disk_then_reads_suspended() {
    let mut sim = suspending_one();
    assert_eq!(sim.cause(1), Cause::Suspending);
    let marked = |cmd: &Cmd| matches!(cmd, Cmd::MarkSuspended { .. });
    sim.drive_leaving(&marked);
    sim.apply(marked);
    assert_eq!(sim.cause(1), Cause::Suspending, "marked, not yet on disk");
    sim.save();
    sim.drive();
    assert_eq!(sim.cause(1), Cause::Suspended);
}

#[test]
fn a_suspend_taken_drops_the_wake_and_its_step_and_the_next_wake_resumes_the_pane() {
    let mut sim = Sim::starting(start_facts());
    sim.pane_facts(1, |pane| pane.idle = StartIdle::Parked);
    let ask = sim.intent(wake(1));
    let step = sim.accepted_op(ask);
    let due = sim.pending_matching(is_wake).remove(0);
    let ask = sim.intent(Intent::Suspend { project: test_project_id(), pane: PaneId(1) });
    sim.accepted_op(ask);
    assert_eq!(sim.row(1), None, "owed nothing once its suspend is taken");
    assert!(!sim.state.ops.contains_key(&step), "its step is taken back");
    sim.send(Event::Answered { id: due.id, outcome: Outcome::Applied { revision: Some(Revision(9)) } });
    assert_eq!(sim.row(1), None, "an answer that comes anyway moves nothing");
    sim.drive();
    sim.pane_facts(1, |pane| pane.idle = StartIdle::Suspended { at: "2026-12-01T10:00:00Z".into() });
    let ask = sim.intent(wake(1));
    let resume = sim.accepted_op(ask);
    assert!(matches!(sim.state.ops[&resume].kind, Kind::Resume { .. }), "a resume, not the old wake joined");
    assert!(!sim.pending_matching(|cmd| matches!(cmd, Cmd::ClearSuspended { .. })).is_empty());
}

#[test]
fn a_suspended_pane_needs_a_wake_before_it_can_restart() {
    let mut sim = suspended_one();
    let ask = sim.intent(sim.restart_request(PaneId(1), RestartMode::Resume));
    assert_eq!(sim.refusal(ask), Some(Refusal::Busy));
    sim.drive();
    assert!(sim.state.world.panes[&PaneId(1)].suspended, "a restart leaves it suspended");
    let ask = sim.intent(wake(1));
    let resume = sim.accepted_op(ask);
    assert!(sim.state.ops.get(&resume).is_some_and(|op| matches!(op.kind, Kind::Resume { .. })), "a resume, not the restart joined");
    assert_eq!(sim.pending_matching(is_clear).len(), 1);
}

#[test]
fn a_suspended_pane_asked_for_by_name_is_resumed_as_its_attempt_and_a_refused_resume_drops_it() {
    for refused in [false, true] {
        let mut sim = suspending_one();
        sim.drive();
        sim.pane_facts(1, |pane| pane.idle = StartIdle::Suspended { at: "2026-12-01T10:00:00Z".into() });
        let ask = sim.intent(wake(1));
        let resume = sim.accepted_op(ask);
        assert!(matches!(sim.state.ops[&resume].kind, Kind::Resume { .. }));
        assert_eq!(sim.row(1).map(|row| (row.run, row.debt)), Some((RunId(resume), Some(Debt::Manual))));
        let again = sim.intent(wake(1));
        assert_eq!(sim.accepted_op(again), resume, "asked again, it joins the resume");
        assert_eq!(view(&sim, 1).unwrap().actions.suspend_block, Some(start::SuspendBlock::Busy));
        let suspend = sim.intent(Intent::Suspend { project: test_project_id(), pane: PaneId(1) });
        assert_eq!(sim.refusal(suspend), Some(Refusal::Busy));
        let cleared = |cmd: &Cmd| matches!(cmd, Cmd::ClearSuspended { .. });
        if refused {
            sim.reply(cleared, Outcome::Rejected { why: why("gone") });
            assert_eq!(sim.row(1), None, "the wake the resume was is dropped");
            assert_eq!(sim.cause(1), Cause::Suspended);
            continue;
        }
        sim.apply(cleared);
        sim.save();
        sim.drive();
        assert_eq!(sim.cause(1), Cause::Suspended, "until the facts show the marker cleared");
        let from = Some(WakeFrom::Suspended { at: "2026-12-01T10:00:00Z".into() });
        sim.pane_facts(1, |pane| pane.idle = StartIdle::Waking { origin: WakeOrigin::Manual, from });
        assert!(matches!(&sim.steps(1)[..], [due] if is_probe(&due.cmd)), "it rises: its folder is looked at");
    }
}

#[test]
fn a_restart_accepted_owes_its_pane_the_start_back_and_one_refused_owes_nothing() {
    let (mut sim, _, _) = fresh_and_running();
    sim.facts(|facts| facts.active = Some(elsewhere()));
    let ask = sim.intent(sim.restart_request(PaneId(1), RestartMode::Fresh));
    sim.apply(|cmd| matches!(cmd, Cmd::Retire { .. }));
    let by = sim.accepted_op(ask);
    assert_eq!(sim.row(1).map(|row| (row.run, row.debt)), Some((RunId(by), Some(Debt::Restart { pinned: true, by, mode: RestartMode::Fresh }))));
    assert_eq!(sim.cause(1), Cause::Restarting);
    sim.drive();
    sim.pane_facts(1, |fact| fact.slot = Slot::Empty);
    sim.drive();
    assert!(
        matches!(sim.stage(1), Some(Stage::Prepared { mode: PlanMode::Fresh { choice: None }, result: PlanResult::Ready { .. }, .. })),
        "owed its start back off screen, its plan made: {:?}",
        sim.stage(1)
    );

    let mut held = suspending_one();
    let ask = held.intent(held.restart_request(PaneId(1), RestartMode::Resume));
    assert!(held.refusal(ask).is_some());
    assert_eq!(held.row(1), None);
}

#[test]
fn a_restart_cannot_interrupt_the_put_down_of_a_restored_pane() {
    let mut sim = Sim::starting(start_facts());
    sim.facts(|facts| {
        facts.panes.get_mut(&PaneId(1)).expect("pane 1").idle = restoring();
    });
    let old = sim.pending_matching(is_wake).remove(0).id.op;
    let ask = sim.intent(sim.restart_request(PaneId(1), RestartMode::Resume));
    assert_eq!(sim.refusal(ask), Some(Refusal::Busy));
    assert!(sim.state.ops.contains_key(&old));
    assert_eq!(sim.pending_matching(is_wake)[0].id.op, old);
}

#[test]
fn a_wake_that_joined_a_refused_put_down_asks_anew_when_asked_again() {
    let mut sim = Sim::starting(start_facts());
    sim.facts(|facts| {
        facts.panes.get_mut(&PaneId(1)).expect("pane 1").idle = restoring();
    });
    let park = sim.pending_matching(is_wake).remove(0).id.op;
    let ask = sim.intent(wake(1));
    assert_eq!(sim.accepted_op(ask), park, "a wake during the put-down joins it");
    sim.reply(is_wake, Outcome::Rejected { why: why("changed") });
    assert_eq!(sim.cause(1), Cause::Facts);
    let ask = sim.intent(wake(1));
    let step = sim.accepted_op(ask);
    assert!(sim.state.ops.contains_key(&step), "a step that stands behind the id");
    let wakes = sim.pending_matching(is_wake);
    assert!(matches!(&wakes[..], [due] if due.id.op == step && matches!(due.cmd, Cmd::SetWake { edit: WakeEdit::BeginManual, .. })), "{wakes:?}");
}

#[test]
fn a_refused_step_waits_only_for_the_set_after_the_one_it_was_decided_on() {
    let mut sim = Sim::starting(start_facts());
    sim.facts(|facts| {
        facts.panes.get_mut(&PaneId(1)).expect("pane 1").idle = restoring();
    });
    assert_eq!(sim.pending_matching(is_wake).len(), 1);
    // The page sees the pane change before it answers the put-down.
    sim.pane_facts(1, |pane| pane.idle = StartIdle::Ready);
    sim.reply(is_wake, Outcome::Rejected { why: why("changed") });
    assert_eq!(sim.cause(1), Cause::Inactive, "the facts after its own are here already");
    assert_eq!(sim.row(1), None);
    assert!(sim.pending_matching(is_wake).is_empty());
}

#[test]
fn a_pane_closed_leaves_no_row() {
    let (mut sim, _, _) = fresh_and_running();
    assert!(sim.row(1).is_some());
    sim.close(close_agent(1));
    sim.drive();
    assert_eq!(sim.row(1), None, "gone from the world, whatever the facts still say");
    sim.facts(|facts| {
        facts.panes.remove(&PaneId(1));
    });
    assert_eq!(sim.cause(1), Cause::Gone);
}

#[test]
fn a_wake_that_could_only_wait_is_refused_and_the_same_facts_again_ask_nothing() {
    let mut sim = Sim::starting(start_facts());
    sim.facts(|facts| {
        facts.catalog_ready = false;
        facts.panes.get_mut(&PaneId(1)).expect("pane 1").idle = StartIdle::Parked;
    });
    let next = sim.state.next;
    let ask = sim.intent(wake(1));
    assert_eq!(sim.refusal(ask), Some(Refusal::Busy), "no id that no work stands behind");
    assert_eq!((sim.row(1), sim.state.next), (None, next));
    assert_eq!(sim.cause(1), Cause::Catalog);
    assert!(snapshot(&sim.state).operations.open.is_empty(), "a wait is no operation");
    let waiting = sim.state.clone();
    sim.facts(|_| {});
    assert_eq!((&sim.state.ops, &sim.state.starts.rows, sim.state.next), (&waiting.ops, &waiting.starts.rows, waiting.next), "no step, no id");
    assert!(sim.owed().is_empty() && sim.timers().is_empty());
    assert!(!sim.warnings().contains(&Warning::NotSettled { rounds: 64 }));
}

#[test]
fn nothing_starts_without_a_project_of_the_world_on_screen_owed_or_not() {
    for active in [None, Some(ProjectId("ws-gone".into()))] {
        let mut sim = Sim::starting(start_facts());
        sim.intent(wake(1));
        sim.drive();
        sim.facts(|facts| facts.active = active.clone());
        assert_eq!(sim.cause(1), Cause::Active, "{active:?}");
        assert_eq!(sim.cause(2), Cause::Active, "{active:?}");
    }
}

#[test]
fn a_remote_pane_runs_only_where_its_team_has_its_folder() {
    let mut sim = Sim::starting(start_facts());
    sim.pane_facts(1, |pane| {
        pane.remote = true;
        pane.cwd = None;
    });
    assert_eq!(sim.cause(1), Cause::Placement);
    sim.state.world.panes.get_mut(&PaneId(1)).expect("pane 1").remote = true;
    sim.facts(|facts| {
        on_screen(facts);
        facts.panes.get_mut(&PaneId(1)).expect("pane 1").cwd = Some(Dir::new("/wt/kd-app-1"));
    });
    assert!(matches!(&sim.steps(1)[..], [due] if is_plan(&due.cmd)), "{:?}", sim.steps(1));
}

#[test]
fn a_pane_down_on_screen_is_prepared_fresh_and_the_plan_the_page_shows_ends_its_preparing() {
    let mut sim = Sim::starting(start_facts());
    sim.facts(on_screen);
    let steps = sim.steps(1);
    assert!(
        matches!(&steps[..], [due] if matches!(&due.cmd, Cmd::PreparePlan { mode: PlanMode::Fresh { choice: None }, cwd, .. } if *cwd == Dir::new("/wt/kd-app-1"))),
        "a pane not waking has no folder looked at: {steps:?}"
    );
    let plan = steps[0].id;
    assert_eq!(sim.row(1).map(|row| (row.run, row.step)), Some((RunId(plan.op), Some(plan.op))), "its first step names its attempt");
    assert_eq!(sim.cause(1), Cause::InFlight);
    sim.apply(|cmd| is_plan(cmd) && for_pane(cmd, 1));
    assert!(matches!(sim.stage(1), Some(Stage::Prepared { mode: PlanMode::Fresh { choice: None }, result: PlanResult::Ready { plan: ready }, .. }) if *ready == plan), "{:?}", sim.stage(1));
    assert_eq!(sim.cause(1), Cause::Facts, "until the page shows the plan it holds");
    sim.pane_facts(1, |pane| pane.plan = Some(plan));
    assert_eq!(sim.stage(1), Some(&Stage::Built { plan, mode: PlanMode::Fresh { choice: None } }));
    let measures = sim.steps(1);
    assert!(matches!(&measures[..], [due] if matches!(due.cmd, Cmd::Measure { plan: of, pass: Pass::Before, epoch: 1, .. } if of == plan)), "built: its first size is asked: {measures:?}");
    let next = sim.state.next;
    sim.facts(|_| {});
    assert_eq!((sim.steps(1).len(), sim.state.next), (1, next), "asked once");
    // Let go of while its size is asked: whatever the size, made again.
    sim.pane_facts(1, |pane| pane.plan = None);
    sim.apply(|cmd| is_measure(cmd) && for_pane(cmd, 1));
    assert_eq!(sim.cause(1), Cause::InFlight);
    assert!(sim.state.permits.is_empty(), "no permit for a plan the page let go of");
    let again = sim.steps(1);
    assert!(matches!(&again[..], [due] if due.id != plan && matches!(due.cmd, Cmd::PreparePlan { mode: PlanMode::Fresh { choice: None }, .. })), "a plan the page let go of is made again: {again:?}");
}

#[test]
fn a_waking_pane_here_has_its_folder_looked_at_first_and_one_on_a_server_starts_there_anew() {
    let mut sim = Sim::starting(start_facts());
    sim.state.world.panes.get_mut(&PaneId(3)).expect("pane 3").remote = true;
    owe_launch(&mut sim, vec![PaneId(1), PaneId(3)]);
    sim.facts(|facts| {
        on_screen(facts);
        for n in [1, 3] {
            let pane = facts.panes.get_mut(&PaneId(n)).expect("a pane");
            pane.idle = restoring();
            pane.conversation = Some(conversation());
        }
        facts.panes.get_mut(&PaneId(3)).expect("pane 3").remote = true;
    });
    let restore = resumed_by(WakeOrigin::Restore);
    let looks = sim.steps(1);
    assert!(matches!(&looks[..], [due] if matches!(&due.cmd, Cmd::ProbeDir { dir, .. } if *dir == Dir::new("/wt/kd-app-1"))), "{looks:?}");
    let remote = sim.steps(3);
    assert!(matches!(&remote[..], [due] if matches!(due.cmd, Cmd::PreparePlan { mode: PlanMode::Fresh { choice: None }, .. })), "its conversation is its endpoint's: {remote:?}");
    sim.apply(|cmd| is_probe(cmd) && for_pane(cmd, 1));
    let builds = sim.steps(1);
    assert!(matches!(&builds[..], [due] if matches!(&due.cmd, Cmd::PreparePlan { mode, .. } if *mode == restore)), "the folder stands: {builds:?}");
    let plan = builds[0].id;
    sim.apply(|cmd| is_plan(cmd) && for_pane(cmd, 1));
    let clears = sim.steps(1);
    assert!(
        matches!(&clears[..], [due] if matches!(&due.cmd, Cmd::SetWake { edit: WakeEdit::ClearIdle, expected, .. } if *expected == restoring())),
        "prepared, it is a restore no more: {clears:?}"
    );
    sim.apply(|cmd| is_wake(cmd) && for_pane(cmd, 1));
    assert_eq!(sim.cause(1), Cause::Facts);
    sim.pane_facts(1, |pane| {
        pane.idle = StartIdle::Ready;
        pane.plan = Some(plan);
    });
    assert_eq!(sim.stage(1), Some(&Stage::Built { plan, mode: restore }));
    assert!(matches!(&sim.steps(1)[..], [due] if matches!(due.cmd, Cmd::Measure { pass: Pass::Before, .. })), "{:?}", sim.steps(1));
}

#[test]
fn a_remote_restart_cannot_replace_the_conversation_with_a_fresh_launch() {
    let mut sim = Sim::starting(start_facts());
    sim.state.world.panes.get_mut(&PaneId(3)).expect("pane 3").remote = true;
    sim.pane_facts(3, |pane| {
        pane.remote = true;
        pane.conversation = Some(conversation());
    });
    let ask = sim.intent(sim.restart_request(PaneId(3), RestartMode::Resume));
    assert_eq!(sim.refusal(ask), Some(Refusal::Busy));
    assert!(sim.steps(3).is_empty());
}

#[test]
fn a_restore_into_a_folder_gone_is_held_where_it_is() {
    let mut sim = restoring_on_screen();
    sim.reply(|cmd| is_probe(cmd) && for_pane(cmd, 1), probed(ProbeResult::Missing));
    assert_eq!(sim.stage(1), Some(&Stage::Held { cause: Hold::MissingDir { dir: Dir::new("/wt/kd-app-1") } }));
    assert_eq!(sim.cause(1), Cause::MissingDir);
    assert!(sim.steps(1).is_empty(), "nothing is tried in a folder that is gone");
}

fn relocate(pane: u64) -> Intent {
    Intent::Relocate { project: test_project_id(), pane: PaneId(pane), to: team("r"), role: None }
}

fn is_move(cmd: &Cmd) -> bool {
    matches!(cmd, Cmd::MovePane { .. })
}

fn is_clear(cmd: &Cmd) -> bool {
    matches!(cmd, Cmd::ClearSuspended { .. })
}

/// Pane `pane` coming back on screen by a restore, to its conversation, and
/// its folder found gone.
fn held_for_its_folder(pane: u64) -> Sim {
    let mut sim = Sim::starting(start_facts());
    owe_launch(&mut sim, vec![PaneId(pane)]);
    sim.facts(|facts| {
        on_screen(facts);
        let fact = facts.panes.get_mut(&PaneId(pane)).expect("the pane");
        fact.idle = restoring();
        fact.conversation = Some(conversation());
    });
    sim.reply(|cmd| is_probe(cmd) && for_pane(cmd, pane), probed(ProbeResult::Missing));
    assert_eq!(sim.cause(pane), Cause::MissingDir);
    sim
}

/// Suspend a live pane and report that the page released its process.
fn suspending_one() -> Sim {
    let mut sim = Sim::starting(start_facts());
    let slot = live(&mut sim, 1);
    let Slot::Live { session, .. } = slot else { unreachable!() };
    sim.pane_facts(1, |pane| pane.slot = slot);
    assert_eq!(view(&sim, 1).unwrap().actions.suspend_block, None);
    let ask = sim.intent(Intent::Suspend { project: test_project_id(), pane: PaneId(1) });
    sim.accepted_op(ask);
    sim.send(Event::SessionEnded { session });
    sim.pane_facts(1, |pane| pane.slot = Slot::Empty);
    sim
}

/// Pane 1 suspended, as the facts have it.
fn suspended_one() -> Sim {
    let mut sim = suspending_one();
    sim.drive();
    sim.pane_facts(1, |pane| pane.idle = StartIdle::Suspended { at: "2026-12-01T10:00:00Z".into() });
    sim
}

#[test]
fn a_start_fresh_brings_the_pane_it_moved_up_by_its_one_ask_once_the_facts_show_the_move_and_with_no_conversation() {
    // Pane 1 moves to the root's team; pane 3 is on it already, its move
    // unchanged and its conversation kept.
    for (pane, moves) in [(1, true), (3, false)] {
        let mut sim = held_for_its_folder(pane);
        let ask = sim.intent(relocate(pane));
        if moves {
            sim.apply(is_move);
        } else {
            sim.reply(is_move, Outcome::Unchanged { revision: None });
        }
        let Some(Answer::Accepted { op, .. }) = sim.answer(ask) else { panic!("pane {pane}: the move is answered once it is in: {:?}", sim.answer(ask)) };
        // Owed its start anew by the person, under the move's id.
        let fresh = Debt::Restart { pinned: false, by: op, mode: RestartMode::Fresh };
        assert_eq!(sim.row(pane).map(|row| (row.run, row.debt)), Some((RunId(op), Some(fresh))), "pane {pane}");
        if moves {
            // Read from no facts that still have it where it was.
            assert_eq!(sim.cause(1), Cause::Facts);
            assert!(sim.steps(1).is_empty(), "nothing is asked before the facts show the move");
            sim.pane_facts(1, |fact| {
                fact.team = team("r");
                fact.cwd = Some(Dir::new("/repo"));
                fact.input = 2;
                fact.conversation = None;
            });
        }
        let marks = sim.steps(pane);
        assert!(matches!(&marks[..], [due] if matches!(due.cmd, Cmd::SetWake { edit: WakeEdit::BeginManual, .. })), "pane {pane}: {marks:?}");
        // A wake the person asks meanwhile joins it, its way kept.
        let woke = sim.intent(wake(pane));
        assert_eq!(sim.accepted_op(woke), marks[0].id.op, "pane {pane}");
        assert_eq!(sim.row(pane).and_then(|row| row.debt), Some(fresh), "pane {pane}");
        sim.apply(|cmd| is_wake(cmd) && for_pane(cmd, pane));
        sim.pane_facts(pane, |fact| fact.idle = StartIdle::Waking { origin: WakeOrigin::Manual, from: None });
        if !moves {
            // The move kept its conversation: let go of before anything else,
            // and on disk before the start goes on.
            let clears = sim.steps(pane);
            assert!(matches!(&clears[..], [due] if matches!(due.cmd, Cmd::SetWake { edit: WakeEdit::ClearConversation, .. })), "{clears:?}");
            sim.apply(|cmd| is_wake(cmd) && for_pane(cmd, pane));
            sim.save();
            sim.pane_facts(pane, |fact| fact.conversation = None);
        }
        // Its folder there found: made fresh, once.
        sim.reply(|cmd| is_probe(cmd) && for_pane(cmd, pane), probed(ProbeResult::Present));
        let builds = sim.steps(pane);
        assert!(matches!(&builds[..], [due] if matches!(due.cmd, Cmd::PreparePlan { mode: PlanMode::Fresh { choice: None }, .. })), "pane {pane}: {builds:?}");
    }

    // A pane that is not down is owed nothing: a live one is not started twice.
    let mut sim = Sim::starting(start_facts());
    let ask = sim.intent(relocate(2));
    sim.apply(is_move);
    assert!(matches!(sim.answer(ask), Some(Answer::Accepted { .. })));
    assert_eq!(sim.row(2), None);
}

#[test]
fn a_second_start_fresh_joins_the_first_one_s_start_suspended_or_under_way() {
    // Both moves of a suspended pane in before its resume is: one resume,
    // one attempt.
    let mut sim = suspended_one();
    let asks = [sim.intent(relocate(1)), sim.intent(relocate(1))];
    sim.apply(is_move);
    for ask in asks {
        assert!(matches!(sim.answer(ask), Some(Answer::Accepted { .. })), "each move answered");
    }
    // A wake asked before the resume is on disk joins it too.
    let woke = sim.intent(wake(1));
    assert!(matches!(sim.answer(woke), Some(Answer::Accepted { .. })));
    let clears = sim.pending_matching(is_clear);
    assert!(matches!(&clears[..], [due] if due.cmd == Cmd::ClearSuspended { project: test_project_id(), pane: PaneId(1) }), "{clears:?}");
    assert_eq!(sim.row(1).map(|row| row.run), Some(RunId(clears[0].id.op)), "the resume is its one attempt");
    assert!(matches!(sim.row(1).and_then(|row| row.debt), Some(Debt::Restart { mode: RestartMode::Fresh, .. })), "its way kept");

    // A second one while the first one's plan is made: that build stays out,
    // and no other is asked.
    let mut sim = held_for_its_folder(1);
    sim.intent(relocate(1));
    sim.apply(is_move);
    sim.pane_facts(1, |fact| {
        fact.team = team("r");
        fact.cwd = Some(Dir::new("/repo"));
        fact.input = 2;
        fact.conversation = None;
    });
    sim.apply(|cmd| is_wake(cmd) && for_pane(cmd, 1));
    sim.pane_facts(1, |fact| fact.idle = StartIdle::Waking { origin: WakeOrigin::Manual, from: None });
    sim.apply(|cmd| is_probe(cmd) && for_pane(cmd, 1));
    let out: Vec<_> = sim.steps(1).into_iter().map(|due| due.id).collect();
    assert!(matches!(&sim.steps(1)[..], [due] if is_plan(&due.cmd)), "the plan is out");
    let again = sim.intent(relocate(1));
    sim.reply(is_move, Outcome::Unchanged { revision: None });
    assert!(matches!(sim.answer(again), Some(Answer::Accepted { .. })));
    assert_eq!(sim.steps(1).into_iter().map(|due| due.id).collect::<Vec<_>>(), out, "the same build, still out");
}

#[test]
fn a_start_fresh_of_a_suspended_pane_joins_the_resume_a_wake_began_before_its_move_and_makes_it_fresh() {
    let mut sim = suspended_one();
    let moved = sim.intent(relocate(1));
    let woke = sim.intent(wake(1));
    let resume = sim.accepted_op(woke);
    sim.apply(is_move);
    assert!(matches!(sim.answer(moved), Some(Answer::Accepted { .. })));
    let clears = sim.pending_matching(is_clear);
    assert!(matches!(&clears[..], [due] if due.id.op == resume), "one resume, the wake's: {clears:?}");
    let row = sim.row(1).expect("its row");
    assert_eq!(row.run, RunId(resume), "its attempt kept");
    assert!(matches!(row.debt, Some(Debt::Restart { mode: RestartMode::Fresh, .. })), "made fresh: {:?}", row.debt);
    assert!(row.need_rev.is_some(), "read from the facts that show the move");
}

#[test]
fn a_start_fresh_over_a_wake_building_its_conversation_begins_that_attempt_again_fresh() {
    // On the root's team already: the move is unchanged, the conversation
    // kept. Its answer comes while the wake's plan is made — or once made,
    // the marker cleared and its size asked, or its size or its plan
    // refused as of facts not here yet — a wake asked again in that wait.
    for how in ["building", "built", "resized", "replanned, woken"] {
        let built = matches!(how, "built" | "resized");
        let mut sim = Sim::starting(start_facts());
        sim.pane_facts(3, |fact| {
            fact.idle = StartIdle::Parked;
            fact.conversation = Some(conversation());
        });
        sim.intent(wake(3));
        sim.apply(|cmd| is_wake(cmd) && for_pane(cmd, 3));
        sim.pane_facts(3, |fact| fact.idle = StartIdle::Waking { origin: WakeOrigin::Manual, from: None });
        sim.apply(|cmd| is_probe(cmd) && for_pane(cmd, 3));
        let builds = sim.steps(3);
        assert!(matches!(&builds[..], [due] if matches!(&due.cmd, Cmd::PreparePlan { mode, .. } if *mode == resumed_by(WakeOrigin::Manual))), "{builds:?}");
        let run = sim.row(3).expect("its row").run;
        let ask = sim.intent(relocate(3));
        if built {
            let plan = builds[0].id;
            sim.apply(|cmd| is_plan(cmd) && for_pane(cmd, 3));
            sim.apply(|cmd| is_wake(cmd) && for_pane(cmd, 3));
            sim.pane_facts(3, |fact| {
                fact.idle = StartIdle::Ready;
                fact.plan = Some(plan);
            });
            let sizes = sim.steps(3);
            assert!(matches!(&sizes[..], [due] if is_measure(&due.cmd)), "{sizes:?}");
        }
        if how == "built" {
            sim.apply(|cmd| is_measure(cmd) && for_pane(cmd, 3));
            assert!(sim.steps(3).is_empty() && matches!(sim.stage(3), Some(Stage::Sized { .. })), "nothing let in while its move is unanswered: {:?}", sim.stage(3));
        }
        let seq = sim.state.starts.facts.as_ref().expect("facts").seq;
        let stale = Outcome::Start { result: crate::domain::command::StartResult::Stale { seq: seq + 1 } };
        match how {
            "resized" => sim.reply(|cmd| is_measure(cmd) && for_pane(cmd, 3), stale),
            "replanned, woken" => sim.reply(|cmd| is_plan(cmd) && for_pane(cmd, 3), stale),
            _ => {}
        }
        sim.reply(is_move, Outcome::Unchanged { revision: None });
        assert!(matches!(sim.answer(ask), Some(Answer::Accepted { .. })));
        if matches!(how, "resized" | "replanned, woken") {
            assert!(sim.steps(3).is_empty(), "{how}: nothing before the facts it waits for");
        }
        if how == "replanned, woken" {
            let woke = sim.intent(wake(3));
            assert!(matches!(sim.answer(woke), Some(Answer::Accepted { .. })));
            assert!(matches!(sim.row(3).and_then(|row| row.debt), Some(Debt::Restart { mode: RestartMode::Fresh, .. })), "its way kept: {:?}", sim.row(3));
        }
        if matches!(how, "resized" | "replanned, woken") {
            sim.pane_facts(3, |fact| fact.size_epoch += 1);
        }
        // Its step taken back; the same attempt, its conversation let go of first.
        let clears = sim.steps(3);
        assert!(matches!(&clears[..], [due] if matches!(due.cmd, Cmd::SetWake { edit: WakeEdit::ClearConversation, .. })), "{how}: {clears:?}");
        assert_eq!(sim.row(3).map(|row| row.run), Some(run), "{how}");
        sim.apply(|cmd| is_wake(cmd) && for_pane(cmd, 3));
        sim.save();
        sim.pane_facts(3, |fact| fact.conversation = None);
        if !built {
            sim.apply(|cmd| is_probe(cmd) && for_pane(cmd, 3));
        }
        let builds = sim.steps(3);
        assert!(matches!(&builds[..], [due] if matches!(due.cmd, Cmd::PreparePlan { mode: PlanMode::Fresh { choice: None }, .. })), "{how}: {builds:?}");
    }
}

#[test]
fn a_start_fresh_asked_once_a_launch_is_out_leaves_that_launch_be_unless_it_is_refused() {
    let ways = ["wake", "restore"];
    for (by, how) in ways.into_iter().flat_map(|by| ["handed", "refused after", "refused before"].map(|how| (by, how))) {
        let how = &format!("{by}, {how}")[..];
        let mut sim = Sim::starting(start_facts());
        if by == "wake" {
            sim.pane_facts(3, |fact| {
                fact.idle = StartIdle::Parked;
                fact.conversation = Some(conversation());
            });
            sim.intent(wake(3));
            sim.apply(|cmd| is_wake(cmd) && for_pane(cmd, 3));
            sim.pane_facts(3, |fact| fact.idle = StartIdle::Waking { origin: WakeOrigin::Manual, from: None });
        } else {
            owe_launch(&mut sim, vec![PaneId(3)]);
            sim.facts(|facts| {
                on_screen(facts);
                for (&pane, fact) in facts.panes.iter_mut() {
                    fact.idle = if pane == PaneId(3) { restoring() } else { StartIdle::Parked };
                }
                facts.panes.get_mut(&PaneId(3)).expect("pane 3").conversation = Some(conversation());
            });
        }
        let plan = {
            sim.apply(|cmd| is_probe(cmd) && for_pane(cmd, 3));
            let plan = sim.steps(3).remove(0).id;
            sim.apply(|cmd| is_plan(cmd) && for_pane(cmd, 3));
            sim.apply(|cmd| is_wake(cmd) && for_pane(cmd, 3));
            sim.pane_facts(3, |fact| {
                fact.idle = StartIdle::Ready;
                fact.plan = Some(plan);
            });
            plan
        };
        assert!(matches!(sim.stage(3), Some(Stage::Built { plan: of, .. }) if *of == plan), "{how}: {:?}", sim.stage(3));
        sim.apply(|cmd| is_measure(cmd) && for_pane(cmd, 3));
        sim.apply(|cmd| is_measure(cmd) && for_pane(cmd, 3));
        let open = sim.steps(3);
        assert!(matches!(&open[..], [due] if is_open(&due.cmd)), "{open:?}");
        let (stage, run) = (sim.stage(3).cloned(), sim.row(3).expect("its row").run);
        let ask = sim.intent(relocate(3));
        let seq = sim.state.starts.facts.as_ref().expect("facts").seq;
        let stale = Outcome::Start { result: StartResult::Stale { seq: seq + 1 } };
        if how.ends_with("refused before") {
            sim.reply(|cmd| is_open(cmd) && for_pane(cmd, 3), stale.clone());
        }
        sim.reply(is_move, Outcome::Unchanged { revision: None });
        assert!(matches!(sim.answer(ask), Some(Answer::Accepted { .. })));
        if !how.ends_with("refused before") {
            // The page may be opening it already: its answer finds it as it was.
            assert_eq!(sim.stage(3).cloned(), stage, "{how}");
            assert_eq!(sim.steps(3), open, "{how}");
        }
        if how.ends_with("handed") {
            sim.apply(|cmd| is_open(cmd) && for_pane(cmd, 3));
            assert!(matches!(sim.row(3), Some(row) if matches!(row.stage, Stage::Opening { handed: true, .. }) && row.debt.is_none()), "{how}: {:?}", sim.row(3));
            continue;
        }
        if how.ends_with("refused after") {
            sim.reply(|cmd| is_open(cmd) && for_pane(cmd, 3), stale);
        }
        // Not opened: the same attempt, its conversation let go of first, once
        // the facts it was refused on are here.
        assert!(sim.steps(3).is_empty(), "{how}");
        sim.pane_facts(3, |fact| fact.size_epoch += 1);
        let clears = sim.steps(3);
        assert!(matches!(&clears[..], [due] if matches!(due.cmd, Cmd::SetWake { edit: WakeEdit::ClearConversation, .. })), "{how}: {clears:?}");
        assert_eq!(sim.row(3).map(|row| row.run), Some(run), "{how}");
        sim.apply(|cmd| is_wake(cmd) && for_pane(cmd, 3));
        sim.save();
        sim.pane_facts(3, |fact| fact.conversation = None);
        let builds = sim.steps(3);
        assert!(matches!(&builds[..], [due] if matches!(due.cmd, Cmd::PreparePlan { mode: PlanMode::Fresh { choice: None }, .. })), "{how}: {builds:?}");
    }
}

#[test]
fn a_start_fresh_of_a_suspended_pane_after_a_refused_restart_takes_its_own_resume_as_the_attempt() {
    let mut sim = suspended_one();
    let ask = sim.intent(sim.restart_request(PaneId(1), RestartMode::Resume));
    assert_eq!(sim.refusal(ask), Some(Refusal::Busy));
    sim.drive();
    let ask = sim.intent(relocate(1));
    sim.apply(is_move);
    assert!(matches!(sim.answer(ask), Some(Answer::Accepted { .. })));
    let clears = sim.pending_matching(is_clear);
    assert!(matches!(&clears[..], [_]), "{clears:?}");
    assert_eq!(sim.row(1).map(|row| row.run), Some(RunId(clears[0].id.op)), "the resume's, not the restart's");
    // Its resume refused: what it owed the pane goes with it.
    sim.reply(is_clear, Outcome::Rejected { why: why("changed") });
    sim.drive();
    assert_eq!(sim.row(1), None);
}

#[test]
fn a_start_fresh_whose_move_lands_once_the_pane_is_being_or_was_suspended_since_owes_it_nothing() {
    for late in [false, true] {
        let mut sim = held_for_its_folder(1);
        let moved = sim.intent(relocate(1));
        let suspend = sim.intent(Intent::Suspend { project: test_project_id(), pane: PaneId(1) });
        assert_eq!(sim.refusal(suspend), None);
        if late {
            // The move's answer comes only once the suspend is on disk.
            sim.drive_leaving(&is_move);
            assert!(sim.state.world.panes[&PaneId(1)].suspended);
        }
        sim.apply(is_move);
        assert!(matches!(sim.answer(moved), Some(Answer::Accepted { .. })), "late: {late}");
        assert_eq!(sim.row(1), None, "late: {late}: nothing is owed a pane suspended since");
        assert!(sim.pending_matching(is_clear).is_empty(), "late: {late}: not resumed");
        sim.drive();
        assert!(sim.state.world.panes[&PaneId(1)].suspended, "late: {late}");
        assert_eq!(sim.row(1), None, "late: {late}");
        // Asked back, it is resumed: no start the move owed stands in for that.
        sim.pane_facts(1, |fact| fact.idle = StartIdle::Suspended { at: "2026-12-01T10:00:00Z".into() });
        sim.intent(wake(1));
        assert_eq!(sim.pending_matching(is_clear).len(), 1, "late: {late}");
    }

    // Suspended when the move was asked, then woken and suspended again
    // before its answer: the later suspend stands.
    let mut sim = suspended_one();
    let moved = sim.intent(relocate(1));
    sim.intent(wake(1));
    sim.drive_leaving(&is_move);
    assert!(!sim.state.world.panes[&PaneId(1)].suspended, "woken");
    let suspend = sim.intent(Intent::Suspend { project: test_project_id(), pane: PaneId(1) });
    assert_eq!(sim.refusal(suspend), None);
    sim.drive_leaving(&is_move);
    assert!(sim.state.world.panes[&PaneId(1)].suspended, "suspended again");
    sim.apply(is_move);
    assert!(matches!(sim.answer(moved), Some(Answer::Accepted { .. })));
    assert!(sim.pending_matching(is_clear).is_empty(), "not resumed");
    assert_eq!(sim.row(1), None);
}

#[test]
fn a_start_fresh_of_a_suspended_pane_resumes_it_by_its_one_ask_and_a_resume_refused_owes_it_nothing() {
    for refused in [false, true] {
        let mut sim = suspended_one();
        let ask = sim.intent(relocate(1));
        sim.apply(is_move);
        let Some(Answer::Accepted { op, .. }) = sim.answer(ask) else { panic!("refused: {refused}: one answer, the move's") };
        let clears = sim.pending_matching(is_clear);
        assert!(matches!(&clears[..], [due] if due.cmd == Cmd::ClearSuspended { project: test_project_id(), pane: PaneId(1) }), "refused: {refused}: {clears:?}");
        let resume = clears[0].id.op;
        let fresh = Debt::Restart { pinned: false, by: op, mode: RestartMode::Fresh };
        assert_eq!(sim.row(1).map(|row| (row.run, row.debt)), Some((RunId(resume), Some(fresh))), "refused: {refused}: the resume is its attempt");
        if refused {
            sim.reply(is_clear, Outcome::Rejected { why: why("changed") });
            sim.drive();
            assert_eq!(sim.row(1), None, "what the resume owed it goes with it");
            assert!(sim.state.world.panes[&PaneId(1)].suspended);
        } else {
            sim.apply(is_clear);
            sim.save();
            sim.drive();
            assert!(!sim.state.world.panes[&PaneId(1)].suspended);
            assert_eq!(sim.row(1).map(|row| row.debt), Some(Some(fresh)), "owed its start");
        }
    }

    // One no installed plugin could start stays suspended; the hold for
    // the folder it left goes.
    let mut sim = suspended_one();
    sim.intent(wake(1));
    sim.apply(is_clear);
    sim.save();
    sim.drive();
    sim.pane_facts(1, |fact| fact.idle = StartIdle::Waking { origin: WakeOrigin::Manual, from: Some(WakeFrom::Suspended { at: "2026-12-01T10:00:00Z".into() }) });
    sim.reply(|cmd| is_probe(cmd) && for_pane(cmd, 1), probed(ProbeResult::Missing));
    sim.drive();
    sim.pane_facts(1, |fact| {
        fact.idle = StartIdle::Suspended { at: "2026-12-01T10:00:00Z".into() };
        fact.available = false;
    });
    assert!(matches!(sim.stage(1), Some(Stage::Held { cause: Hold::MissingDir { .. } })), "{:?}", sim.row(1));
    let clears = sim.carried.iter().filter(|cmd| is_clear(cmd)).count();
    let ask = sim.intent(relocate(1));
    sim.apply(is_move);
    assert!(matches!(sim.answer(ask), Some(Answer::Accepted { .. })));
    assert!(sim.pending_matching(is_clear).is_empty());
    assert_eq!(sim.carried.iter().filter(|cmd| is_clear(cmd)).count(), clears, "not resumed");
    assert_eq!(sim.row(1), None, "no folder it left is said gone");
}

#[test]
fn a_restore_whose_look_or_resume_failed_keeps_its_conversation_and_waits() {
    for resume_failed in [false, true] {
        let mut sim = restoring_on_screen();
        if resume_failed {
            sim.apply(|cmd| is_probe(cmd) && for_pane(cmd, 1));
            sim.reply(|cmd| is_plan(cmd) && for_pane(cmd, 1), prepared(PlanResult::Unavailable));
        } else {
            sim.reply(|cmd| is_probe(cmd) && for_pane(cmd, 1), probed(ProbeResult::Fault));
        }
        assert_eq!(sim.cause(1), Cause::WakeFailed);
        assert!(sim.steps(1).is_empty());
        assert_eq!(sim.state.starts.facts.as_ref().unwrap().panes[&PaneId(1)].conversation, Some(conversation()));
        unmoved(&mut sim, |sim| sim.facts(|_| {}));
    }
}

#[test]
fn a_wake_asked_while_a_restore_looks_or_builds_joins_that_step_and_carries_it_on_as_asked_for() {
    for building in [false, true] {
        let mut sim = restoring_on_screen();
        if building {
            sim.apply(|cmd| is_probe(cmd) && for_pane(cmd, 1));
        }
        let out = sim.steps(1).remove(0).id;
        let ask = sim.intent(wake(1));
        assert_eq!(sim.accepted_op(ask), out.op, "building: {building}: the wake joins the step out");
        assert_eq!(sim.row(1).and_then(|row| row.debt), Some(Debt::Manual));
        sim.apply(|cmd| (is_probe(cmd) || is_plan(cmd)) && for_pane(cmd, 1));
        let marks = sim.steps(1);
        assert!(matches!(&marks[..], [due] if matches!(due.cmd, Cmd::SetWake { edit: WakeEdit::BeginManual, .. })), "building: {building}: {marks:?}");
        sim.apply(|cmd| is_wake(cmd) && for_pane(cmd, 1));
        sim.pane_facts(1, |pane| pane.idle = StartIdle::Waking { origin: WakeOrigin::Manual, from: None });
        let manual = resumed_by(WakeOrigin::Manual);
        if building {
            // Built for the restore, kept for the person who asked.
            let clears = sim.steps(1);
            assert!(matches!(&clears[..], [due] if matches!(due.cmd, Cmd::SetWake { edit: WakeEdit::ClearIdle, .. })), "{clears:?}");
            sim.apply(|cmd| is_wake(cmd) && for_pane(cmd, 1));
            sim.pane_facts(1, |pane| {
                pane.idle = StartIdle::Ready;
                pane.plan = Some(out);
            });
            assert_eq!(sim.stage(1), Some(&Stage::Built { plan: out, mode: manual }));
        } else {
            let builds = sim.steps(1);
            assert!(matches!(&builds[..], [due] if matches!(&due.cmd, Cmd::PreparePlan { mode, .. } if *mode == manual)), "{builds:?}");
        }
        let calls = sim.carried.iter().filter(|cmd| (is_probe(cmd) || is_plan(cmd)) && for_pane(cmd, 1)).count();
        assert_eq!(calls, if building { 2 } else { 1 }, "building: {building}: each asked once");
        if building {
            // Its marker cleared, its plan's way is its own to keep.
            sim.pane_facts(1, |pane| pane.input = 2);
            let again = sim.steps(1);
            let manual = resumed_by(WakeOrigin::Manual);
            assert!(
                matches!(&again[..], [due] if matches!(&due.cmd, Cmd::PreparePlan { mode, target, .. } if *mode == manual && target.input == 2)),
                "made again to the same conversation, not started fresh: {again:?}"
            );
        }
    }
}

#[test]
fn a_pane_woken_from_a_suspension_into_a_folder_gone_is_suspended_again_as_it_was_and_never_started_fresh() {
    let marked = |cmd: &Cmd| matches!(cmd, Cmd::MarkSuspended { .. });
    for refused in [false, true] {
        let mut sim = suspending_one();
        sim.drive();
        let at = "2026-12-01T10:00:00Z";
        sim.pane_facts(1, |pane| pane.idle = StartIdle::Suspended { at: at.into() });
        sim.intent(wake(1));
        sim.apply(|cmd| matches!(cmd, Cmd::ClearSuspended { .. }));
        sim.save();
        sim.drive();
        sim.pane_facts(1, |pane| pane.idle = StartIdle::Waking { origin: WakeOrigin::Manual, from: Some(WakeFrom::Suspended { at: at.into() }) });
        sim.reply(|cmd| is_probe(cmd) && for_pane(cmd, 1), probed(ProbeResult::Missing));
        sim.drive_leaving(&marked);
        let marks = sim.pending_matching(marked);
        assert!(matches!(&marks[..], [due] if matches!(due.cmd, Cmd::MarkSuspended { pane: PaneId(1), put_back: true, .. })), "put back, its date kept: {marks:?}");
        if refused {
            sim.reply(marked, Outcome::Rejected { why: why("changed") });
            sim.drive();
            assert!(!sim.state.world.panes[&PaneId(1)].suspended, "the deck would not put it back");
            assert_eq!(sim.cause(1), Cause::PutBackRefused);
            assert_eq!(view(&sim, 1).and_then(|view| view.wake_failed), Some(WakeFailure::FolderGone), "its card says its folder is gone");
            sim.pane_facts(1, |pane| pane.input = 2);
            assert_eq!(sim.cause(1), Cause::PutBackRefused, "held until asked for again, whatever its inputs do");
        } else {
            sim.apply(marked);
            sim.save();
            sim.drive();
            assert_eq!(sim.cause(1), Cause::Suspended);
        }
        assert!(sim.carried.iter().all(|cmd| !(is_plan(cmd) && for_pane(cmd, 1))), "refused: {refused}: never started fresh");
    }
}

#[test]
fn a_wake_by_request_that_failed_puts_a_parked_pane_back_down_and_a_new_wake_starts_over() {
    for refused in [false, true] {
        let mut sim = Sim::starting(start_facts());
        sim.pane_facts(1, |pane| {
            pane.idle = StartIdle::Parked;
            pane.conversation = Some(conversation());
        });
        sim.intent(wake(1));
        sim.apply(|cmd| is_wake(cmd) && for_pane(cmd, 1));
        sim.pane_facts(1, |pane| pane.idle = StartIdle::Waking { origin: WakeOrigin::Manual, from: Some(WakeFrom::Parked) });
        sim.reply(|cmd| is_probe(cmd) && for_pane(cmd, 1), probed(ProbeResult::Fault));
        let fails = sim.steps(1);
        assert!(matches!(&fails[..], [due] if matches!(due.cmd, Cmd::SetWake { edit: WakeEdit::FailWake, .. })), "{fails:?}");
        if refused {
            sim.reply(|cmd| is_wake(cmd) && for_pane(cmd, 1), Outcome::Rejected { why: why("changed") });
            assert_eq!(sim.cause(1), Cause::PutBackRefused);
            sim.pane_facts(1, |pane| pane.input = 2);
            assert_eq!(sim.cause(1), Cause::PutBackRefused, "held until asked for again, whatever its inputs do");
        } else {
            sim.apply(|cmd| is_wake(cmd) && for_pane(cmd, 1));
            sim.pane_facts(1, |pane| pane.idle = StartIdle::Parked);
            assert_eq!(sim.cause(1), Cause::Parked);
        }
        assert!(sim.carried.iter().all(|cmd| !is_plan(cmd)) && sim.pending_matching(is_plan).is_empty(), "refused: {refused}: never started fresh");
        // Its card says what of the wake failed — its folder could not be
        // looked at — whatever holds it down now.
        assert_eq!(view(&sim, 1).map(|view| view.wake_failed), Some(Some(WakeFailure::Folder)), "refused: {refused}");
        let ask = sim.intent(wake(1));
        assert_eq!(view(&sim, 1).map(|view| view.wake_failed), Some(None), "refused: {refused}: asked again, the failure is the last attempt's");
        let step = sim.accepted_op(ask);
        let first = &sim.state.ops[&step].sent[0].cmd;
        let anew = if refused { is_probe(first) } else { matches!(first, Cmd::SetWake { edit: WakeEdit::BeginManual, .. }) };
        assert!(anew, "refused: {refused}: asked again, it starts over: {first:?}");
    }
}

#[test]
fn a_conversation_continued_onto_a_team_starts_from_the_plan_its_own_prepare_made() {
    let mut sim = Sim::starting(root_facts());
    let ask = sim.intent(resume_history());
    let plan = sim.pending_matching(|cmd| matches!(cmd, Cmd::PrepareResume { .. })).remove(0).id;
    sim.drive();
    let Some(Answer::Accepted { minted, .. }) = sim.answer(ask) else { panic!("{:?}", sim.answer(ask)) };
    let pane = minted.panes[0].0;
    let manual = resumed_by(WakeOrigin::Manual);
    assert_eq!(sim.stage(pane), Some(&Stage::AwaitPlan { plan, mode: manual.clone() }), "named at its seat, kept past its operation");
    sim.facts(|facts| {
        facts.panes.insert(PaneId(pane), StartPane { conversation: Some(conversation()), ..start_pane("1", "/wt/kd-app-1") });
    });
    assert_eq!(sim.cause(pane), Cause::PreparedPlan);
    sim.pane_facts(pane, |fact| fact.plan = Some(CommandId { op: plan.op, index: 1 }));
    assert_eq!(sim.cause(pane), Cause::PreparedPlan, "another command's plan is none of its own");
    sim.pane_facts(pane, |fact| fact.plan = Some(plan));
    assert_eq!(sim.stage(pane), Some(&Stage::Built { plan, mode: manual.clone() }));
    assert!(matches!(&sim.steps(pane)[..], [due] if matches!(due.cmd, Cmd::Measure { plan: of, .. } if of == plan)), "{:?}", sim.steps(pane));
    assert!(sim.carried.iter().all(|cmd| !is_probe(cmd) && !is_plan(cmd)), "nothing else is built for it");
    // Named by the facts it was seated on, though no step of its own named it.
    sim.pane_facts(pane, |fact| fact.input = 2);
    let again = sim.steps(pane);
    assert!(
        matches!(&again[..], [due] if matches!(&due.cmd, Cmd::PreparePlan { mode, target, .. } if *mode == manual && target.input == 2)),
        "its inputs moved: made again to the same conversation: {again:?}"
    );
    sim.reply(|cmd| is_plan(cmd) && for_pane(cmd, pane), prepared(PlanResult::Failed));
    assert_eq!(plan_failed_in(&sim, pane), Some(&manual), "the conversation chosen is not traded for a fresh one");
    assert!(sim.steps(pane).is_empty());
}

#[test]
fn a_conversation_continued_by_name_is_not_carried_on_into_a_pane_that_has_another() {
    for later in [false, true] {
        let mut sim = Sim::starting(root_facts());
        let ask = sim.intent(resume_history());
        let plan = sim.pending_matching(|cmd| matches!(cmd, Cmd::PrepareResume { .. })).remove(0).id;
        sim.drive();
        let Some(Answer::Accepted { minted, .. }) = sim.answer(ask) else { panic!("{:?}", sim.answer(ask)) };
        let pane = minted.panes[0].0;
        let manual = resumed_by(WakeOrigin::Manual);
        let other = SessionKey { agent: "cli-a".into(), session: "s-2".into() };
        let shown = |conversation| StartPane { conversation: Some(conversation), plan: Some(plan), ..start_pane("1", "/wt/kd-app-1") };
        if later {
            sim.facts(|facts| {
                facts.panes.insert(PaneId(pane), shown(conversation()));
            });
            assert_eq!(sim.stage(pane), Some(&Stage::Built { plan, mode: manual.clone() }));
            sim.pane_facts(pane, |fact| {
                fact.input = 2;
                fact.conversation = Some(other.clone());
            });
        } else {
            sim.facts(|facts| {
                facts.panes.insert(PaneId(pane), shown(other.clone()));
            });
        }
        assert_eq!(sim.stage(pane), Some(&Stage::Held { cause: Hold::Choose { mode: manual } }), "later: {later}");
        assert!(sim.steps(pane).is_empty(), "later: {later}: neither the old conversation nor a fresh start");
        let run = sim.row(pane).map(|row| row.run).expect("its row");
        let retry = sim.intent(retry_of(&sim, pane, run));
        assert_eq!(sim.refusal(retry), Some(Refusal::NotFound), "later: {later}: only a new choice brings it up");
    }
}

#[test]
fn another_instance_of_a_pane_continued_by_name_waits_for_a_new_choice_whatever_conversation_it_has() {
    for same_conversation in [true, false] {
        let mut sim = Sim::starting(root_facts());
        let ask = sim.intent(resume_history());
        let plan = sim.pending_matching(|cmd| matches!(cmd, Cmd::PrepareResume { .. })).remove(0).id;
        sim.drive();
        let Some(Answer::Accepted { minted, .. }) = sim.answer(ask) else { panic!("{:?}", sim.answer(ask)) };
        let pane = minted.panes[0].0;
        sim.facts(|facts| {
            facts.panes.insert(PaneId(pane), StartPane { conversation: Some(conversation()), plan: Some(plan), ..start_pane("1", "/wt/kd-app-1") });
        });
        let run = sim.row(pane).map(|row| row.run).expect("its row");
        sim.facts(|facts| {
            on_screen(facts);
            let fact = facts.panes.get_mut(&PaneId(pane)).expect("its pane");
            fact.instance = "ws-a#2".into();
            if !same_conversation {
                fact.conversation = Some(SessionKey { agent: "cli-a".into(), session: "s-2".into() });
            }
        });
        assert_eq!(sim.stage(pane), Some(&Stage::Held { cause: Hold::Choose { mode: resumed_by(WakeOrigin::Manual) } }), "same conversation: {same_conversation}");
        let retry = sim.intent(retry_of(&sim, pane, run));
        assert_eq!(sim.refusal(retry), Some(Refusal::NotFound), "same conversation: {same_conversation}: the last instance's attempt");
        let now = sim.row(pane).map(|row| row.run).expect("its row");
        assert_ne!(now, run, "same conversation: {same_conversation}: another attempt");
        let retry = sim.intent(retry_of(&sim, pane, now));
        assert_eq!(sim.refusal(retry), Some(Refusal::NotFound), "same conversation: {same_conversation}: its own attempt asks for a new choice, not the plan again");
        assert!(sim.steps(pane).is_empty(), "same conversation: {same_conversation}: on screen, nothing starts by itself: {:?}", sim.steps(pane));
    }
}

/// A fork onto a team made for it at the project's root.
fn fork_onto_a_new_team() -> Intent {
    Intent::Continue {
        project: test_project_id(),
        landing: Landing::NewTeam { team: team("f"), site: in_root(), draft: draft() },
        source: conversation(),
        how: Continuation::Fork,
        member: draft(),
    }
}

/// The fork under way, and its pane — as the page shows it from now on.
fn the_fork_shown(sim: &mut Sim) -> (OpId, u64) {
    let op = sim.state.ops.iter().find_map(|(&id, op)| matches!(op.kind, Kind::Fork(_)).then_some(id)).expect("the fork");
    let pane = fork_pane(sim, op);
    sim.facts(|facts| {
        facts.panes.insert(pane, start_pane("f", "/repo"));
    });
    (op, pane.0)
}

/// A fork onto a new team, its team made and its hook out: the fork, and
/// its pane, shown.
fn forking_onto_a_new_team() -> (Sim, OpId, u64) {
    let mut sim = Sim::starting(start_facts());
    sim.intent(fork_onto_a_new_team());
    sim.write_journals();
    sim.apply(|cmd| matches!(cmd, Cmd::AddTeam { .. }));
    sim.write_journals();
    let (op, pane) = the_fork_shown(&mut sim);
    (sim, op, pane)
}

#[test]
fn a_forked_pane_waits_for_its_fork_to_bind_and_starts_from_the_plan_the_fork_made() {
    let (mut sim, _, pane) = forking_onto_a_new_team();
    assert_eq!(sim.cause(pane), Cause::ForkPending, "its team made, its conversation still carried over");
    let plan = sim.pending_matching(|cmd| matches!(cmd, Cmd::Fork { .. })).remove(0).id;
    assert_eq!(sim.stage(pane), Some(&Stage::AwaitPlan { plan, mode: PlanMode::Fork }), "the fork's command, named once it is out");
    sim.drive_leaving(&|cmd| matches!(cmd, Cmd::ReportBinding { .. }));
    assert_eq!(sim.cause(pane), Cause::PreparedPlan, "bound: its plan is the fork's");
    sim.pane_facts(pane, |fact| fact.plan = Some(plan));
    assert_eq!(sim.stage(pane), Some(&Stage::Built { plan, mode: PlanMode::Fork }));
    assert!(matches!(&sim.steps(pane)[..], [due] if matches!(due.cmd, Cmd::Measure { plan: of, .. } if of == plan)), "{:?}", sim.steps(pane));
    assert!(sim.carried.iter().all(|cmd| !is_probe(cmd) && !is_plan(cmd)), "nothing else is built for it");
    // Its inputs moved: the fork's plan, made for the old ones, is not
    // taken again, nor made here.
    sim.pane_facts(pane, |fact| fact.input = 2);
    assert_eq!(sim.stage(pane), Some(&Stage::Held { cause: Hold::Choose { mode: PlanMode::Fork } }));
    assert_eq!(sim.cause(pane), Cause::Choose);
    let run = sim.row(pane).map(|row| row.run).expect("its row");
    let retry = sim.intent(retry_of(&sim, pane, run));
    assert_eq!(sim.refusal(retry), Some(Refusal::NotFound), "only its fork makes its plan");
    assert!(sim.steps(pane).is_empty() && sim.carried.iter().all(|cmd| !is_plan(cmd)));
}

#[test]
fn a_forked_pane_the_page_shows_only_once_bound_starts_from_the_forks_plan_alone() {
    let mut sim = Sim::starting(start_facts());
    sim.intent(fork_onto_a_new_team());
    sim.drive_leaving(&|cmd| matches!(cmd, Cmd::ReportBinding { .. }));
    let (op, pane) = the_fork_shown(&mut sim);
    let index = sim.state.ops[&op].sent.iter().position(|sent| matches!(sent.cmd, Cmd::Fork { .. })).expect("its hook");
    let plan = CommandId { op, index: index as u32 };
    assert_eq!(sim.stage(pane), Some(&Stage::AwaitPlan { plan, mode: PlanMode::Fork }));
    assert_eq!(sim.cause(pane), Cause::PreparedPlan);
    assert!(sim.carried.iter().all(|cmd| !is_probe(cmd) && !is_plan(cmd)) && sim.steps(pane).is_empty(), "nothing else is built for it");
}

#[test]
fn a_forked_pane_whose_inputs_move_before_it_takes_its_forks_plan_is_left_to_the_person() {
    let mut sim = Sim::starting(start_facts());
    sim.intent(fork_onto_a_new_team());
    sim.write_journals();
    sim.apply(|cmd| matches!(cmd, Cmd::AddTeam { .. }));
    sim.write_journals();
    let op = sim.state.ops.iter().find_map(|(&id, op)| matches!(op.kind, Kind::Fork(_)).then_some(id)).expect("the fork");
    let pane = fork_pane(&sim, op);
    assert_eq!(sim.pending_matching(|cmd| matches!(cmd, Cmd::Fork { .. })).len(), 1, "its plan out");
    // Shown short of its team's folder: not placed, the fork's plan not taken.
    sim.facts(|facts| {
        facts.panes.insert(pane, start_pane("f", "/wt/kd-not-yet"));
    });
    assert_eq!((sim.cause(pane.0), sim.stage(pane.0)), (Cause::Placement, Some(&Stage::Check)));
    // Its inputs move, then it is placed: the plan made for the old ones is
    // not taken.
    sim.pane_facts(pane.0, |fact| fact.input = 2);
    let mut placed = start_pane("f", "/repo");
    placed.input = 2;
    sim.facts(|facts| {
        facts.panes.insert(pane, placed);
    });
    assert_eq!(sim.stage(pane.0), Some(&Stage::Held { cause: Hold::Choose { mode: PlanMode::Fork } }));
    sim.drive_leaving(&|cmd| matches!(cmd, Cmd::ReportBinding { .. }));
    assert_eq!(sim.stage(pane.0), Some(&Stage::Held { cause: Hold::Choose { mode: PlanMode::Fork } }), "bound, its plan still not taken");
    assert!(sim.steps(pane.0).is_empty() && sim.carried.iter().all(|cmd| !is_open(cmd)));
}

#[test]
fn a_forks_plan_is_not_taken_again_for_another_instance_of_its_pane() {
    let (mut sim, _, pane) = forking_onto_a_new_team();
    let plan = sim.pending_matching(|cmd| matches!(cmd, Cmd::Fork { .. })).remove(0).id;
    sim.drive_leaving(&|cmd| matches!(cmd, Cmd::ReportBinding { .. }));
    sim.pane_facts(pane, |fact| fact.plan = Some(plan));
    assert_eq!(sim.stage(pane), Some(&Stage::Built { plan, mode: PlanMode::Fork }));
    sim.pane_facts(pane, |fact| fact.instance = "ws-a#2".into());
    assert_eq!(sim.stage(pane), Some(&Stage::Held { cause: Hold::Choose { mode: PlanMode::Fork } }), "the same key, made for the last instance");
    assert!(sim.steps(pane).is_empty() && sim.carried.iter().all(|cmd| !is_plan(cmd)));
}

/// Follow a named restart through the page's acknowledgement of Release.
/// Leave the first step of the new launch out for the test to answer.
fn restarting_bound(mode: RestartMode) -> (Sim, OpId) {
    let (mut sim, _, _) = resumed_and_running(WakeOrigin::Manual);
    sim.facts(|facts| facts.active = Some(elsewhere()));
    let ask = sim.intent(sim.restart_request(PaneId(1), mode));
    sim.drive_leaving(&|cmd| !matches!(cmd, Cmd::Retire { .. } | Cmd::Release { .. }));
    let by = sim.accepted_op(ask);
    sim.pane_facts(1, |fact| {
        fact.slot = Slot::Empty;
        fact.plan = None;
    });
    (sim, by)
}

#[test]
fn another_instance_of_a_restarted_pane_is_owed_nothing_of_the_restart() {
    let (mut sim, _) = restarting_bound(RestartMode::Fresh);
    let clear = sim.steps(1).remove(0).id;
    sim.pane_facts(1, |pane| {
        pane.instance = "ws-a#2".into();
        pane.conversation = Some(SessionKey { agent: "cli-a".into(), session: "s-2".into() });
    });
    assert!(!sim.state.ops.contains_key(&clear.op), "its step is taken back");
    assert!(sim.steps(1).is_empty(), "nothing of the restart is asked of the new instance: {:?}", sim.steps(1));
    assert_eq!(sim.row(1).and_then(|row| row.debt), None);
}

#[test]
fn a_pane_whose_fork_is_taken_back_is_not_brought_up_and_the_hooks_late_answer_brings_up_nothing() {
    let (mut sim, op, pane) = forking_onto_a_new_team();
    sim.send(Event::Timer(Timer::Fork { op }));
    assert_eq!(sim.cause(pane), Cause::ForkUndo, "taken back by its deadline, its hook still out");
    assert!(sim.row(pane).is_none(), "what its seat owed it is dropped at once: {:?}", sim.row(pane));
    sim.apply(|cmd| matches!(cmd, Cmd::Fork { .. }));
    sim.send(Event::HookEnded { op });
    sim.drive();
    assert_ne!(sim.cause(pane), Cause::Ready);
    assert!(sim.carried.iter().all(|cmd| !is_probe(cmd) && !is_plan(cmd)), "nothing is built for it");
}

#[test]
fn restarting_before_a_fork_launch_cannot_retire_its_plan() {
    for mode in [RestartMode::Fresh, RestartMode::Resume] {
        let (mut sim, op, pane) = forking_onto_a_new_team();
        let plan = sim.pending_matching(|cmd| matches!(cmd, Cmd::Fork { .. })).remove(0).id;
        sim.drive_leaving(&|cmd| matches!(cmd, Cmd::ReportBinding { .. }));
        sim.pane_facts(pane, |fact| fact.plan = Some(plan));
        assert_eq!(sim.stage(pane), Some(&Stage::Built { plan, mode: PlanMode::Fork }));
        let ask = sim.intent(sim.restart_request(PaneId(pane), mode));
        assert_eq!(sim.refusal(ask), Some(Refusal::Busy));
        assert!(!sim.carried.iter().any(|cmd| matches!(cmd, Cmd::Retire { pane: retired, .. } if *retired == PaneId(pane))));
        assert_eq!(sim.stage(pane), Some(&Stage::Built { plan, mode: PlanMode::Fork }));
        assert!(matches!(&sim.state.ops[&op].kind, Kind::Fork(fork) if fork.stage == ForkStage::Binding), "{mode:?}: the fork waits for the binding of that launch");
    }
}

#[test]
fn restart_leaves_an_unsettled_fork_to_start_from_its_own_plan() {
    let (mut sim, op, pane) = forking_onto_a_new_team();
    let settles = |cmd: &Cmd| matches!(cmd, Cmd::SettleTeam { .. } | Cmd::ReportBinding { .. });
    sim.drive_leaving(&settles);
    assert!(matches!(&sim.state.ops[&op].kind, Kind::Fork(fork) if fork.stage == ForkStage::Adding), "its team not settled");
    let ask = sim.intent(sim.restart_request(PaneId(pane), RestartMode::Fresh));
    assert!(sim.refusal(ask).is_some());
    assert!(matches!(sim.stage(pane), Some(Stage::AwaitPlan { mode: PlanMode::Fork, .. })));
    assert!(sim.steps(pane).is_empty(), "nothing before the fork is bound");
    sim.apply(|cmd| matches!(cmd, Cmd::SettleTeam { .. }));
    sim.drive_leaving(&|cmd| matches!(cmd, Cmd::ReportBinding { .. }) || is_plan(cmd));
    assert!(matches!(sim.stage(pane), Some(Stage::AwaitPlan { mode: PlanMode::Fork, .. })));
    assert!(sim.pending_matching(is_plan).is_empty());
}

#[test]
fn a_plan_made_again_carries_on_only_a_conversation_the_pane_still_has_here() {
    for case in ["conversation", "remote"] {
        let (mut sim, _) = restarting_bound(RestartMode::Resume);
        let plan = sim.steps(1).remove(0).id;
        sim.apply(|cmd| is_plan(cmd) && for_pane(cmd, 1));
        sim.pane_facts(1, |pane| pane.plan = Some(plan));
        assert_eq!(sim.stage(1), Some(&Stage::Built { plan, mode: resumed_by(WakeOrigin::Manual) }), "{case}");
        let other = SessionKey { agent: "cli-a".into(), session: "s-2".into() };
        sim.state.world.panes.get_mut(&PaneId(1)).expect("pane 1").remote = case != "conversation";
        sim.pane_facts(1, |pane| {
            pane.input = 2;
            match case {
                "conversation" => pane.conversation = Some(other.clone()),
                _ => pane.remote = true,
            }
        });
        assert!(sim.steps(1).is_empty(), "{case}");
        assert!(matches!(sim.stage(1), Some(Stage::Held { cause: Hold::Choose { .. } })), "{case}");
    }
}

#[test]
fn a_plan_carrying_its_conversation_on_that_failed_is_built_again_when_asked_though_nothing_is_owed() {
    let mut sim = Sim::starting(start_facts());
    sim.facts(|facts| {
        on_screen(facts);
        let pane = facts.panes.get_mut(&PaneId(1)).expect("pane 1");
        pane.idle = StartIdle::Waking { origin: WakeOrigin::Manual, from: None };
        pane.conversation = Some(conversation());
    });
    sim.apply(|cmd| is_probe(cmd) && for_pane(cmd, 1));
    let plan = sim.steps(1).remove(0).id;
    sim.apply(|cmd| is_plan(cmd) && for_pane(cmd, 1));
    sim.apply(|cmd| is_wake(cmd) && for_pane(cmd, 1));
    sim.pane_facts(1, |pane| {
        pane.idle = StartIdle::Ready;
        pane.plan = Some(plan);
    });
    let manual = resumed_by(WakeOrigin::Manual);
    assert_eq!(sim.stage(1), Some(&Stage::Built { plan, mode: manual.clone() }));
    assert_eq!(sim.row(1).and_then(|row| row.debt), None, "woken without its start owing it");
    sim.pane_facts(1, |pane| pane.input = 2);
    sim.reply(|cmd| is_plan(cmd) && for_pane(cmd, 1), prepared(PlanResult::Failed));
    assert_eq!(plan_failed_in(&sim, 1), Some(&manual));
    let run = sim.row(1).map(|row| row.run).expect("its row");
    let ask = sim.intent(retry_of(&sim, 1, run));
    let retry = sim.accepted_op(ask);
    let plans = sim.steps(1);
    assert!(matches!(&plans[..], [due] if due.id.op == retry && matches!(&due.cmd, Cmd::PreparePlan { mode, .. } if *mode == manual)), "the same conversation: {plans:?}");
}

#[test]
fn a_look_or_a_build_the_page_refused_counts_as_one_that_failed() {
    let mut sim = restoring_on_screen();
    sim.reply(|cmd| is_probe(cmd) && for_pane(cmd, 1), Outcome::Rejected { why: why("threw") });
    assert_eq!(sim.cause(1), Cause::WakeFailed);
    assert!(sim.steps(1).is_empty());
    let mut sim = Sim::starting(start_facts());
    sim.facts(on_screen);
    sim.reply(|cmd| is_plan(cmd) && for_pane(cmd, 1), Outcome::Rejected { why: why("threw") });
    assert_eq!(plan_failed_in(&sim, 1), Some(&PlanMode::Fresh { choice: None }));
    let run = sim.row(1).map(|row| row.run).expect("its row");
    let ask = sim.intent(retry_of(&sim, 1, run));
    let retry = sim.accepted_op(ask);
    let plans = sim.steps(1);
    assert!(matches!(&plans[..], [due] if due.id.op == retry && is_plan(&due.cmd)), "asked again, built again: {plans:?}");
}

#[test]
fn a_restart_to_its_conversation_whose_plan_failed_waits_to_be_asked_again_for_the_same_conversation() {
    let (mut sim, by) = restarting_bound(RestartMode::Resume);
    let manual = resumed_by(WakeOrigin::Manual);
    sim.reply(|cmd| is_plan(cmd) && for_pane(cmd, 1), prepared(PlanResult::Unavailable));
    assert_eq!(plan_failed_in(&sim, 1), Some(&manual));
    assert_eq!(sim.row(1).and_then(|row| row.debt), Some(Debt::Restart { pinned: true, by, mode: RestartMode::Resume }), "still owed its restart");
    assert!(sim.steps(1).is_empty(), "not started fresh");
    let run = sim.row(1).map(|row| row.run).expect("its row");
    let retry = sim.intent(retry_of(&sim, 1, run));
    sim.accepted_op(retry);
    let plans = sim.steps(1);
    assert!(matches!(&plans[..], [due] if matches!(&due.cmd, Cmd::PreparePlan { mode, .. } if *mode == manual)), "the same conversation: {plans:?}");
}

#[test]
fn a_step_out_for_a_pane_that_changed_or_is_stopped_is_taken_back_and_its_late_answer_moves_nothing() {
    for case in ["input", "instance", "project", "close", "archive", "suspend", "restart"] {
        let mut sim = Sim::starting(start_facts());
        sim.facts(on_screen);
        let old = sim.steps(1).remove(0);
        match case {
            "input" => sim.pane_facts(1, |pane| pane.input = 2),
            "instance" => sim.pane_facts(1, |pane| pane.instance = "ws-a#2".into()),
            "project" => sim.pane_facts(1, |pane| pane.project = elsewhere()),
            "close" => {
                sim.close(close_agent(1));
            }
            "archive" => {
                sim.intent(Intent::Archive { project: test_project_id() });
            }
            "suspend" => {
                sim.intent(Intent::Suspend { project: test_project_id(), pane: PaneId(1) });
            }
            _ => {
                let ask = sim.intent(sim.restart_request(PaneId(1), RestartMode::Fresh));
                assert_eq!(sim.refusal(ask), Some(Refusal::Busy));
                assert!(sim.state.ops.contains_key(&old.id.op));
                continue;
            }
        }
        // Whatever the stop owes, carried out; no plan answered.
        sim.drive_leaving(&is_plan);
        assert!(!sim.state.ops.contains_key(&old.id.op), "{case}: its step is taken back");
        let taken = sim.state.clone();
        sim.send(Event::Answered { id: old.id, outcome: prepared(PlanResult::Ready { plan: old.id }) });
        assert_eq!(sim.state, taken, "{case}: its late answer moves nothing");
        let new = sim.steps(1);
        let anew = |due: &Due| due.id != old.id && matches!(&due.cmd, Cmd::PreparePlan { target, .. } if target.input == 2 || target.instance == "ws-a#2");
        match case {
            "input" | "instance" => assert!(matches!(&new[..], [due] if anew(due)), "{case}: asked anew for the pane as it is: {new:?}"),
            _ => assert!(new.is_empty(), "{case}: {new:?}"),
        }
    }
}

#[test]
fn a_step_the_page_found_stale_waits_for_the_set_it_names_and_asks_again_on_it() {
    for named in [2, 3] {
        let mut sim = Sim::starting(start_facts());
        sim.facts(on_screen);
        let first = sim.steps(1).remove(0).id;
        sim.reply(|cmd| is_plan(cmd) && for_pane(cmd, 1), Outcome::Start { result: StartResult::Stale { seq: named } });
        if named == 3 {
            assert_eq!(sim.cause(1), Cause::Facts, "until the set that shows the change");
            assert!(sim.steps(1).is_empty());
            sim.facts(|_| {});
        }
        let again = sim.steps(1);
        assert!(matches!(&again[..], [due] if due.id != first && is_plan(&due.cmd)), "named {named}: asked again once the set is in: {again:?}");
    }
}

/// A retry of the pane's plan for the attempt `run`, naming the build whose
/// failure holds it — none while its plan is not held as failed.
fn retry_of(sim: &Sim, pane: u64, run: RunId) -> Intent {
    let failed_build = match sim.stage(pane) {
        Some(Stage::Held { cause: Hold::PlanFailed { by, .. } }) => *by,
        _ => None,
    };
    Intent::RetryPlan { project: test_project_id(), pane: PaneId(pane), run, failed_build }
}

/// The way of the pane's plan held as failed, while it is held so.
fn plan_failed_in(sim: &Sim, pane: u64) -> Option<&PlanMode> {
    match sim.stage(pane) {
        Some(Stage::Held { cause: Hold::PlanFailed { mode, .. } }) => Some(mode),
        _ => None,
    }
}

#[test]
fn a_retry_names_the_failure_its_card_showed_and_one_from_a_card_a_later_failure_replaced_asks_for_nothing() {
    let mut sim = Sim::starting(start_facts());
    sim.facts(on_screen);
    let run = sim.row(1).map(|row| row.run).expect("its row");
    sim.reply(|cmd| is_plan(cmd) && for_pane(cmd, 1), prepared(PlanResult::Failed));
    // The card shows the first failure; it is clicked twice.
    let shown = retry_of(&sim, 1, run);
    let ask = sim.intent(shown.clone());
    let retry = sim.accepted_op(ask);
    let twice = sim.intent(shown.clone());
    assert_eq!(sim.accepted_op(twice), retry, "a second click while it builds joins it");
    // That build fails too, in the same attempt: its card shows the new
    // failure, and a click on the one it replaced asks for nothing.
    sim.reply(|cmd| is_plan(cmd) && for_pane(cmd, 1), prepared(PlanResult::Failed));
    assert_eq!(sim.row(1).map(|row| row.run), Some(run), "the same attempt");
    assert_eq!(view(&sim, 1).and_then(|view| view.failed_build), Some(CommandId { op: retry, index: 0 }), "the build that failed last");
    let late = sim.intent(shown);
    assert_eq!(sim.refusal(late), Some(Refusal::NotFound), "a click on the card it replaced");
    assert!(sim.steps(1).is_empty(), "nothing built for it: {:?}", sim.steps(1));
    // A click on the card it shows now builds it once more.
    let ask = sim.intent(retry_of(&sim, 1, run));
    let again = sim.accepted_op(ask);
    let plans = sim.steps(1);
    assert!(matches!(&plans[..], [due] if due.id.op == again && is_plan(&due.cmd)), "built once more: {plans:?}");
    // Offered only while its plan is held as failed: not once it builds.
    assert_eq!(view(&sim, 1).and_then(|view| view.failed_build), None);
}

#[test]
fn a_failed_plan_and_its_retry_kept_before_the_build_was_named_still_read_and_a_retry_naming_none_retries_no_named_failure() {
    let build = CommandId { op: OpId(7), index: 0 };
    let without = |value: serde_json::Value, key: &str| {
        let mut value = value;
        value.as_object_mut().expect("an object").remove(key).expect("the key");
        value
    };
    let hold = without(serde_json::to_value(Hold::PlanFailed { mode: PlanMode::Fresh { choice: None }, by: Some(build) }).expect("writes"), "by");
    assert_eq!(serde_json::from_value::<Hold>(hold).expect("reads"), Hold::PlanFailed { mode: PlanMode::Fresh { choice: None }, by: None });
    let stage = without(serde_json::to_value(Stage::Prepared { mode: PlanMode::Fresh { choice: None }, result: PlanResult::Failed, by: Some(build) }).expect("writes"), "by");
    assert_eq!(serde_json::from_value::<Stage>(stage).expect("reads"), Stage::Prepared { mode: PlanMode::Fresh { choice: None }, result: PlanResult::Failed, by: None });
    let retry = |failed_build| Intent::RetryPlan { project: test_project_id(), pane: PaneId(1), run: RunId(OpId(4)), failed_build };
    let intent = without(serde_json::to_value(retry(Some(build))).expect("writes"), "failedBuild");
    assert_eq!(serde_json::from_value::<Intent>(intent).expect("reads"), retry(None));
    // A page that names no build retries no failure a build is named for.
    let mut sim = Sim::starting(start_facts());
    sim.facts(on_screen);
    let run = sim.row(1).map(|row| row.run).expect("its row");
    sim.reply(|cmd| is_plan(cmd) && for_pane(cmd, 1), prepared(PlanResult::Failed));
    let ask = sim.intent(Intent::RetryPlan { project: test_project_id(), pane: PaneId(1), run, failed_build: None });
    assert_eq!(sim.refusal(ask), Some(Refusal::NotFound));
    assert!(sim.steps(1).is_empty());
}

#[test]
fn a_plan_that_failed_is_built_again_only_when_asked_and_once_however_often() {
    let mut sim = Sim::starting(start_facts());
    sim.facts(on_screen);
    let first = sim.steps(1).remove(0).id;
    let run = sim.row(1).map(|row| row.run).expect("its row");
    // A plan kept under another command's name is none of this one's.
    sim.reply(|cmd| is_plan(cmd) && for_pane(cmd, 1), prepared(PlanResult::Ready { plan: CommandId { op: OpId(999), index: 0 } }));
    assert_eq!(plan_failed_in(&sim, 1), Some(&PlanMode::Fresh { choice: None }));
    assert_eq!(sim.cause(1), Cause::PlanFailed);
    assert!(sim.steps(1).is_empty(), "not built again by itself");
    sim.pane_facts(1, |pane| pane.input = 2);
    assert_eq!(sim.cause(1), Cause::PlanFailed, "nor by its inputs moving");
    let other = sim.intent(retry_of(&sim, 1, RunId(OpId(999))));
    assert_eq!(sim.refusal(other), Some(Refusal::NotFound), "another attempt's");
    let ask = sim.intent(retry_of(&sim, 1, run));
    let retry = sim.accepted_op(ask);
    let again = sim.intent(retry_of(&sim, 1, run));
    assert_eq!(sim.accepted_op(again), retry, "asked again while it builds, it joins");
    let plans = sim.steps(1);
    assert!(
        matches!(&plans[..], [due] if due.id.op == retry && due.id != first && matches!(&due.cmd, Cmd::PreparePlan { mode: PlanMode::Fresh { choice: None }, target, .. } if target.run == run && target.input == 2)),
        "built again once, in the same attempt, for the pane as it is: {plans:?}"
    );
}

#[test]
fn a_parked_pane_takes_a_wake_and_refuses_a_restart() {
    let mut sim = Sim::starting(start_facts());
    sim.facts(|facts| {
        let pane = facts.panes.get_mut(&PaneId(1)).expect("pane 1");
        pane.idle = StartIdle::Parked;
        pane.conversation = Some(conversation());
    });
    let ask = sim.intent(sim.restart_request(PaneId(1), RestartMode::Resume));
    assert_eq!(sim.refusal(ask), Some(Refusal::Busy));
    let wake = sim.intent(wake(1));
    sim.accepted_op(wake);
    sim.drive_leaving(&is_wake);
    let marks = sim.steps(1);
    assert!(matches!(&marks[..], [due] if matches!(due.cmd, Cmd::SetWake { edit: WakeEdit::BeginManual, expected: StartIdle::Parked, .. })), "{marks:?}");
    sim.apply(|cmd| is_wake(cmd) && for_pane(cmd, 1));
    sim.pane_facts(1, |pane| pane.idle = StartIdle::Waking { origin: WakeOrigin::Manual, from: Some(WakeFrom::Parked) });
    sim.apply(|cmd| is_probe(cmd) && for_pane(cmd, 1));
    let plans = sim.steps(1);
    let manual = resumed_by(WakeOrigin::Manual);
    assert!(matches!(&plans[..], [due] if matches!(&due.cmd, Cmd::PreparePlan { mode, .. } if *mode == manual)), "{plans:?}");
    assert_eq!(sim.row(1).and_then(|row| row.debt), Some(Debt::Manual));
}

#[test]
fn a_fresh_restart_waits_for_a_team_change_then_checks_and_saves_the_new_start_before_planning() {
    for available in [false, true] {
        let (mut sim, _, _) = resumed_and_running(WakeOrigin::Manual);
        sim.facts(|facts| facts.projects = root_facts().projects);
        let ask = sim.intent(sim.restart_request(PaneId(1), RestartMode::Fresh));
        let change = change_to_other_project_root(&mut sim);
        let saved = sim.intent(change);
        sim.drive_leaving(&|cmd| !matches!(cmd, Cmd::Retire { .. } | Cmd::Release { .. }));
        sim.accepted_op(ask);
        sim.pane_facts(1, |pane| {
            pane.slot = Slot::Empty;
            pane.plan = None;
        });
        assert!(sim.steps(1).is_empty(), "keep the old conversation while the team changes");
        sim.apply(|cmd| matches!(cmd, Cmd::ChangeTeamTarget { .. }));
        assert!(sim.steps(1).is_empty(), "applied but not yet saved");
        sim.save();
        sim.accepted_op(saved);
        let steps = sim.steps(1);
        assert!(matches!(&steps[..], [due] if matches!(&due.cmd, Cmd::ProbeDir { dir, .. } if *dir == Dir::new("/b"))), "{steps:?}");
        if !available {
            sim.reply(|cmd| is_probe(cmd) && for_pane(cmd, 1), probed(ProbeResult::Missing));
            assert!(sim.steps(1).is_empty(), "neither clear the old binding nor fall back");
            assert_eq!(sim.state.world.pane_cwd(&PaneId(1)), Some(Dir::new("/wt/kd-app-1")));
            continue;
        }
        sim.apply(|cmd| is_probe(cmd) && for_pane(cmd, 1));
        sim.apply(|cmd| matches!(cmd, Cmd::BeginFresh { .. }));
        sim.pane_facts(1, |pane| {
            pane.input += 1;
            pane.cwd = Some(Dir::new("/b"));
            pane.conversation = None;
        });
        assert!(matches!(&sim.steps(1)[..], [due] if matches!(due.cmd, Cmd::BeginFresh { .. })));
        sim.save();
        assert!(matches!(&sim.steps(1)[0].cmd, Cmd::PreparePlan { mode: PlanMode::Fresh { .. }, cwd, .. } if *cwd == Dir::new("/b")));
    }
}

#[test]
fn a_fresh_restart_clears_the_conversation_first_and_its_write_stays_out_until_the_deck_is_saved() {
    for saved_first in [true, false] {
        let (mut sim, _) = restarting_bound(RestartMode::Fresh);
        let clears = sim.steps(1);
        assert!(matches!(&clears[..], [due] if matches!(&due.cmd, Cmd::SetWake { edit: WakeEdit::ClearConversation, conversation: Some(_), .. })), "{clears:?}");
        let step = clears[0].id.op;
        sim.apply(|cmd| is_wake(cmd) && for_pane(cmd, 1));
        assert!(sim.state.ops.contains_key(&step), "answered, not yet on disk: the old conversation would come back from it");
        if saved_first {
            sim.save();
            sim.pane_facts(1, |pane| pane.conversation = None);
        } else {
            sim.pane_facts(1, |pane| pane.conversation = None);
            assert_eq!(sim.cause(1), Cause::InFlight, "shown cleared, not yet on disk");
            assert!(sim.pending_matching(|cmd| is_plan(cmd) && for_pane(cmd, 1)).is_empty(), "nothing is built for the restarting pane before the deck is saved");
            sim.save();
        }
        assert!(!sim.state.ops.contains_key(&step));
        let plans = sim.steps(1);
        assert!(matches!(&plans[..], [due] if matches!(due.cmd, Cmd::PreparePlan { mode: PlanMode::Fresh { choice: None }, .. })), "saved first: {saved_first}: {plans:?}");
    }
}

#[test]
fn a_pane_on_a_server_lets_go_of_a_binding_it_was_left_with_before_it_starts_anew() {
    for mode in [RestartMode::Fresh, RestartMode::Resume] {
        let mut sim = Sim::starting(start_facts());
        sim.state.world.panes.get_mut(&PaneId(3)).expect("pane 3").remote = true;
        // Bound on the deck, to a conversation no resume of a remote pane
        // takes: it would come back to none.
        sim.pane_facts(3, |pane| {
            pane.remote = true;
            pane.bound = true;
        });
        let ask = sim.intent(sim.restart_request(PaneId(3), mode));
        assert_eq!(sim.refusal(ask), Some(Refusal::Busy));
        owe_launch(&mut sim, vec![PaneId(3)]);
        // The fixture inserted the launch outside update. Let the machine
        // see it on fresh facts, as it would on the seat's answer.
        sim.facts(|_| {});
        sim.drive_leaving(&is_wake);
        let clears = sim.steps(3);
        assert!(matches!(&clears[..], [due] if matches!(&due.cmd, Cmd::SetWake { edit: WakeEdit::ClearConversation, conversation: None, .. })), "{mode:?}: {clears:?}");
        sim.apply(|cmd| is_wake(cmd) && for_pane(cmd, 3));
        sim.save();
        sim.pane_facts(3, |pane| pane.bound = false);
        let plans = sim.steps(3);
        assert!(matches!(&plans[..], [due] if matches!(due.cmd, Cmd::PreparePlan { mode: PlanMode::Fresh { choice: None }, .. })), "{mode:?}: {plans:?}");
    }
}

#[test]
fn a_pane_written_before_its_binding_or_its_model_was_told_reads_as_having_none() {
    let mut written = serde_json::to_value(start_pane("1", "/wt/kd-app-1")).expect("writes");
    for key in ["bound", "choice"] {
        written.as_object_mut().expect("an object").remove(key).expect("the key");
    }
    assert_eq!(serde_json::from_value::<StartPane>(written).expect("reads"), start_pane("1", "/wt/kd-app-1"));
}

/// Pane 1 on screen — or on a server — its fresh plan built and shown: its
/// first size asked.
fn built_on_screen(remote: bool) -> (Sim, CommandId) {
    let mut sim = Sim::starting(start_facts());
    sim.state.world.panes.get_mut(&PaneId(1)).expect("pane 1").remote = remote;
    sim.facts(|facts| {
        on_screen(facts);
        facts.panes.get_mut(&PaneId(1)).expect("pane 1").remote = remote;
    });
    let plan = sim.steps(1).remove(0).id;
    sim.apply(|cmd| is_plan(cmd) && for_pane(cmd, 1));
    sim.pane_facts(1, |pane| pane.plan = Some(plan));
    (sim, plan)
}

/// Pane 1 let in under its permit: its second size asked.
fn leased_on_screen() -> (Sim, CommandId, PermitId) {
    let (mut sim, plan) = built_on_screen(false);
    sim.apply(|cmd| is_measure(cmd) && for_pane(cmd, 1));
    let Some(Stage::Leased { permit, .. }) = sim.stage(1).cloned() else { panic!("{:?}", sim.stage(1)) };
    (sim, plan, permit)
}

/// Pane 1's launch on its way to the terminal: its open out, under its
/// permit.
fn opening_on_screen() -> (Sim, CommandId, PermitId, Due) {
    let (mut sim, plan, permit) = leased_on_screen();
    sim.apply(|cmd| is_measure(cmd) && for_pane(cmd, 1));
    let open = sim.steps(1).remove(0);
    assert!(is_open(&open.cmd), "{open:?}");
    (sim, plan, permit, open)
}

fn own(pane: u64) -> LaunchOwner {
    LaunchOwner::Pane { pane: PaneId(pane) }
}

/// The permits the machine has a lapse owed for.
fn permit_timers(sim: &Sim) -> Vec<PermitId> {
    sim.timers()
        .into_iter()
        .filter_map(|event| match event {
            Event::Timer(Timer::Permit { permit }) => Some(permit),
            _ => None,
        })
        .collect()
}

/// A start that waits, asked again by the same input, moves nothing: no
/// new id, no new effect, no row or permit changed, and the machine settles.
fn unmoved(sim: &mut Sim, again: impl FnOnce(&mut Sim)) {
    let (next, owed, permits, rows) = (sim.state.next, sim.owed(), sim.state.permits.clone(), sim.state.starts.rows.clone());
    again(sim);
    assert_eq!(sim.state.next, next, "no new id");
    assert_eq!(sim.owed(), owed, "no new effect");
    assert_eq!((&sim.state.permits, &sim.state.starts.rows), (&permits, &rows));
    assert!(!sim.warnings().contains(&Warning::NotSettled { rounds: 64 }));
}

#[test]
fn a_built_pane_is_let_in_by_its_first_size_and_opens_at_its_second() {
    for remote in [false, true] {
        let (mut sim, plan) = built_on_screen(remote);
        let (owner, dir) = if remote { (LaunchOwner::Remote { pane: PaneId(1) }, None) } else { (own(1), Some(Dir::new("/wt/kd-app-1"))) };
        assert!(sim.state.permits.is_empty() && permit_timers(&sim).is_empty(), "remote: {remote}: nothing let in before its size is known");
        let first = sim.steps(1).remove(0);
        sim.send(Event::Answered { id: first.id, outcome: grid(80, 24, 1) });
        let Some(Stage::Leased { plan: leased, mode: PlanMode::Fresh { choice: None }, permit }) = sim.stage(1).cloned() else { panic!("remote: {remote}: {:?}", sim.stage(1)) };
        assert_eq!(leased, plan);
        assert_eq!(sim.state.permits.get(&permit), Some(&Permit { project: test_project_id(), owner: Some(owner.clone()), dir: dir.clone(), branches: vec![], space: None, nested: None, nested_resolved: None, through: None, place: None }), "remote: {remote}: let in as the launch it is");
        assert_eq!(permit_timers(&sim), vec![permit], "remote: {remote}: one lapse owed for it");
        let second = sim.steps(1);
        assert!(
            matches!(&second[..], [due] if matches!(due.cmd, Cmd::Measure { plan: of, pass: Pass::After { permit: under }, epoch: 1, .. } if of == plan && under == permit)),
            "remote: {remote}: measured again under its permit: {second:?}"
        );
        // Its first answer said again: taken once.
        unmoved(&mut sim, |sim| sim.send(Event::Answered { id: first.id, outcome: grid(80, 24, 1) }));
        sim.send(Event::Answered { id: second[0].id, outcome: grid(132, 50, 1) });
        let opens = sim.steps(1);
        let [open] = &opens[..] else { panic!("remote: {remote}: {opens:?}") };
        assert!(
            matches!(&open.cmd, Cmd::OpenPane { plan: of, mode: PlanMode::Fresh { choice: None }, permit: under, owner: by, dir: at, cols: 132, rows: 50, epoch: 1, .. } if *of == plan && *under == permit && *by == owner && *at == dir),
            "remote: {remote}: opened at its second size, never its first: {open:?}"
        );
        assert_eq!(sim.stage(1), Some(&Stage::Opening { launch: Launch { open: open.id, plan, mode: PlanMode::Fresh { choice: None }, epoch: 1 }, permit: Some(permit), handed: false }));
        assert_eq!(sim.cause(1), Cause::Starting);
        assert_eq!(permit_timers(&sim), vec![permit], "remote: {remote}: still its one lapse");
    }
}

#[test]
fn a_size_not_known_waits_for_its_inputs_to_move_and_a_permit_held_for_it_goes_back() {
    let answers = [
        measured(MeasureResult::NotYet { missing: Missing::Cell, epoch: 1 }),
        measured(MeasureResult::Fault { code: MeasureFault::Ask, epoch: 1 }),
        Outcome::Rejected { why: why("threw") },
    ];
    for after in [false, true] {
        for answer in answers.clone() {
            let (mut sim, plan) = built_on_screen(false);
            if after {
                sim.apply(|cmd| is_measure(cmd) && for_pane(cmd, 1));
                assert_eq!(sim.state.permits.len(), 1);
            }
            let measure = sim.steps(1).remove(0);
            sim.send(Event::Answered { id: measure.id, outcome: answer.clone() });
            assert_eq!(sim.stage(1), Some(&Stage::WaitSize { plan, mode: PlanMode::Fresh { choice: None }, epoch: 1 }), "after: {after}: {answer:?}");
            assert_eq!(sim.cause(1), Cause::Size);
            assert!(sim.state.permits.is_empty() && permit_timers(&sim).is_empty(), "after: {after}: {answer:?}: its permit goes back");
            unmoved(&mut sim, |sim| sim.facts(|_| {}));
            unmoved(&mut sim, |sim| sim.send(Event::Answered { id: measure.id, outcome: answer.clone() }));
            assert!(sim.steps(1).is_empty(), "after: {after}: {answer:?}: nothing asked before its size inputs move");
            sim.pane_facts(1, |pane| pane.size_epoch = 2);
            let again = sim.steps(1);
            assert!(
                matches!(&again[..], [due] if matches!(due.cmd, Cmd::Measure { pass: Pass::Before, epoch: 2, .. })),
                "after: {after}: {answer:?}: asked from the first once they moved: {again:?}"
            );
        }
    }
}

#[test]
fn a_size_known_only_for_inputs_that_moved_since_is_asked_once_more_and_never_opened_at() {
    // Answered for inputs ahead of the ones it was asked at.
    let (mut sim, _) = built_on_screen(false);
    sim.reply(|cmd| is_measure(cmd) && for_pane(cmd, 1), grid(80, 24, 2));
    assert!(matches!(sim.stage(1), Some(Stage::WaitSize { epoch: 1, .. })), "{:?}", sim.stage(1));
    assert!(sim.state.permits.is_empty());
    sim.pane_facts(1, |pane| pane.size_epoch = 2);
    let again = sim.steps(1);
    assert!(matches!(&again[..], [due] if matches!(due.cmd, Cmd::Measure { pass: Pass::Before, epoch: 2, .. })), "{again:?}");
    // Its inputs moved while it was measured: the size stands for the ones
    // asked at, and the new ones are asked once more.
    let (mut sim, _) = built_on_screen(false);
    sim.pane_facts(1, |pane| pane.size_epoch = 2);
    sim.reply(|cmd| is_measure(cmd) && for_pane(cmd, 1), grid(80, 24, 1));
    assert!(sim.state.permits.is_empty(), "not let in on a size it has no more");
    let again = sim.steps(1);
    assert!(matches!(&again[..], [due] if matches!(due.cmd, Cmd::Measure { pass: Pass::Before, epoch: 2, .. })), "{again:?}");
}

#[test]
fn a_second_size_that_comes_back_for_inputs_moved_since_it_was_asked_is_never_opened_at() {
    let (mut sim, _) = built_on_screen(false);
    sim.apply(|cmd| is_measure(cmd) && for_pane(cmd, 1));
    assert_eq!(sim.state.permits.len(), 1);
    let after = sim.steps(1).remove(0);
    assert!(matches!(after.cmd, Cmd::Measure { pass: Pass::After { .. }, epoch: 1, .. }), "{:?}", after.cmd);
    // Its inputs move while the second size is out; the size comes back,
    // ready, for the ones it was asked at.
    sim.pane_facts(1, |pane| pane.size_epoch = 2);
    sim.send(Event::Answered { id: after.id, outcome: grid(80, 24, 1) });
    assert!(sim.state.permits.is_empty(), "its permit goes back");
    let next = sim.steps(1);
    assert!(next.iter().all(|due| !matches!(due.cmd, Cmd::OpenPane { .. })), "not opened at a size it has no more: {next:?}");
    assert!(matches!(&next[..], [due] if matches!(due.cmd, Cmd::Measure { pass: Pass::Before, epoch: 2, .. })), "asked from the first: {next:?}");
}

#[test]
fn a_failed_wake_kept_before_its_failure_was_named_still_reads_as_its_plan_failing() {
    for kind in ["wakeFailed", "putBackRefused"] {
        let hold: Hold = serde_json::from_value(json!({ "kind": kind })).expect("reads");
        let failed = match hold {
            Hold::WakeFailed { failed } | Hold::PutBackRefused { failed } => failed,
            other => panic!("{kind} read as {other:?}"),
        };
        assert_eq!(failed, WakeFailure::Plan, "{kind}");
    }
}

#[test]
fn an_occupied_hold_kept_before_it_could_be_closed_still_reads_as_shown() {
    let hold: Hold = serde_json::from_value(json!({ "kind": "occupied", "registry": "live" })).expect("reads");
    assert_eq!(hold, Hold::Occupied { registry: RegistryResult::Live, dismissed: false });
}

#[test]
fn a_pane_is_let_in_only_once_nothing_stands_in_its_launchs_way_and_is_never_asked_for_in_a_loop() {
    // A session of its own still alive: not let in until it is over.
    let (mut sim, _) = built_on_screen(false);
    let session = sim.appear(own(1), None, Some("/wt/kd-app-1"));
    sim.reply(|cmd| is_measure(cmd) && for_pane(cmd, 1), grid(80, 24, 1));
    assert!(matches!(sim.stage(1), Some(Stage::Sized { epoch: 1, .. })), "{:?}", sim.stage(1));
    assert_eq!(sim.cause(1), Cause::Busy);
    assert!(sim.state.permits.is_empty());
    unmoved(&mut sim, |sim| sim.facts(|_| {}));
    sim.send(Event::SessionEnded { session });
    assert_eq!(sim.state.permits.len(), 1, "let in once it is over");
    assert!(matches!(&sim.steps(1)[..], [due] if matches!(due.cmd, Cmd::Measure { pass: Pass::After { .. }, .. })), "{:?}", sim.steps(1));
    // Its folder going with its team: no permit is taken for it, and one
    // held goes back.
    for leased in [false, true] {
        let (mut sim, _) = built_on_screen(false);
        if leased {
            sim.apply(|cmd| is_measure(cmd) && for_pane(cmd, 1));
            assert_eq!(sim.state.permits.len(), 1);
        }
        sim.close(disband("1", consent_for_team_1()));
        sim.drive_leaving(&|cmd| is_plan(cmd) || is_measure(cmd) || is_open(cmd));
        assert!(sim.state.permits.is_empty() && permit_timers(&sim).is_empty(), "leased: {leased}: {:?}", sim.state.permits);
        assert!(sim.row(1).is_none() && sim.steps(1).is_empty(), "leased: {leased}: {:?}", sim.row(1));
    }
}

#[test]
fn a_launch_whose_plan_or_owner_changed_under_its_permit_gives_the_permit_back() {
    for case in ["plan", "remote", "folder"] {
        let (mut sim, _, permit) = leased_on_screen();
        sim.pane_facts(1, |pane| match case {
            "plan" => pane.plan = None,
            "remote" => pane.remote = true,
            _ => pane.cwd = Some(Dir::new("/wt/kd-app-2")),
        });
        assert!(!sim.state.permits.contains_key(&permit), "{case}: its permit goes back, its second measure not waited out");
        assert!(sim.pending_matching(is_open).is_empty(), "{case}: nothing opened as the launch it was let in as");
        let next = sim.steps(1);
        match case {
            "plan" => assert!(matches!(&next[..], [due] if is_plan(&due.cmd)), "{case}: made again: {next:?}"),
            "remote" => {
                assert!(next.is_empty());
                assert_eq!(sim.cause(1), Cause::Placement);
                sim.state.world.panes.get_mut(&PaneId(1)).expect("pane 1").remote = true;
                sim.facts(|_| {});
                assert!(matches!(&sim.steps(1)[..], [due] if matches!(due.cmd, Cmd::Measure { pass: Pass::Before, .. })));
                sim.apply(|cmd| is_measure(cmd) && for_pane(cmd, 1));
                let remote = Permit { project: test_project_id(), owner: Some(LaunchOwner::Remote { pane: PaneId(1) }), dir: None, branches: vec![], space: None, nested: None, nested_resolved: None, through: None, place: None };
                assert_eq!(sim.state.permits.values().collect::<Vec<_>>(), vec![&remote], "{case}: let in anew as the launch it is now");
            }
            _ => assert!(next.is_empty(), "{case}: not placed where its team is: {next:?}"),
        }
    }
}

#[test]
fn a_permit_that_lapses_before_its_launch_is_handed_over_starts_it_over_only_once_the_page_says_it_never_took_it() {
    // Lapsed while its second size is asked: see
    // `a_second_measure_is_not_waited_out_once_its_permit_lapses_or_its_size_moves`.
    // Lapsed once its open is out: the permit goes, the link to the open
    // stays, and its open stays out as it was.
    let (mut sim, _, permit, open) = opening_on_screen();
    sim.send(Event::Timer(Timer::Permit { permit }));
    let Some(Stage::Opening { launch, permit: None, handed: false }) = sim.stage(1).cloned() else { panic!("{:?}", sim.stage(1)) };
    assert_eq!(launch.open, open.id);
    assert_eq!(sim.steps(1).iter().map(|due| due.id).collect::<Vec<_>>(), vec![open.id], "its open stays out, under its id");
    assert!(matches!(admit(&mut sim, permit, 1, "/wt/kd-app-1"), Answer::Refused { refusal: Refusal::NotFound }), "its permit is gone");
    // No answer proves nothing: nothing is measured anew.
    unmoved(&mut sim, |sim| sim.facts(|_| {}));
    // The page says it never took it: measured anew from the first.
    let seq = sim.state.starts.facts.as_ref().expect("facts").seq;
    sim.reply(|cmd| is_open(cmd) && for_pane(cmd, 1), Outcome::Start { result: StartResult::Stale { seq } });
    assert!(matches!(&sim.steps(1)[..], [due] if matches!(due.cmd, Cmd::Measure { pass: Pass::Before, .. })), "{:?}", sim.steps(1));
    assert!(sim.state.permits.is_empty());
}

#[test]
fn a_launch_is_admitted_whichever_comes_first_its_admission_or_the_pages_hand_off_and_only_once() {
    for order in ["admit", "handed", "slot"] {
        let (mut sim, plan, permit, open) = opening_on_screen();
        let launch = Launch { open: open.id, plan, mode: PlanMode::Fresh { choice: None }, epoch: 1 };
        match order {
            "handed" => {
                sim.apply(|cmd| is_open(cmd) && for_pane(cmd, 1));
                assert_eq!(sim.stage(1), Some(&Stage::Opening { launch: launch.clone(), permit: Some(permit), handed: true }));
                assert!(sim.state.permits.contains_key(&permit), "held until admitted");
            }
            "slot" => {
                // Its own slot shows the page has it, its answer not in yet.
                sim.pane_facts(1, |pane| pane.slot = Slot::Starting { open: open.id });
                assert_eq!(sim.stage(1), Some(&Stage::Opening { launch: launch.clone(), permit: Some(permit), handed: true }));
            }
            _ => {}
        }
        let Answer::Admitted { attempt } = admit(&mut sim, permit, 1, "/wt/kd-app-1") else { panic!("{order}: {:?}", sim.state.permits) };
        assert_eq!(sim.stage(1), Some(&Stage::Started { launch: launch.clone(), attempt }), "{order}");
        assert!(sim.state.permits.is_empty() && permit_timers(&sim).is_empty(), "{order}: spent");
        if order == "admit" {
            // The page's word on the open, late, only confirms it.
            assert_eq!(sim.steps(1).iter().map(|due| due.id).collect::<Vec<_>>(), vec![open.id]);
            sim.apply(|cmd| is_open(cmd) && for_pane(cmd, 1));
            assert_eq!(sim.stage(1), Some(&Stage::Started { launch: launch.clone(), attempt }));
        }
        assert!(matches!(admit(&mut sim, permit, 1, "/wt/kd-app-1"), Answer::Refused { refusal: Refusal::NotFound }), "{order}: a second admission");
        unmoved(&mut sim, |sim| sim.facts(|_| {}));
        assert!(sim.steps(1).iter().all(|due| due.id == open.id), "{order}: nothing more is asked: {:?}", sim.steps(1));
    }
}

#[test]
fn a_launch_its_start_has_not_handed_over_is_not_admitted_and_an_open_refused_is_not_tried_again() {
    // Let in, not handed over yet.
    let (mut sim, _, permit) = leased_on_screen();
    assert!(matches!(admit(&mut sim, permit, 1, "/wt/kd-app-1"), Answer::Refused { refusal: Refusal::TargetLeaving }), "not the launch its start hands over");
    assert!(sim.state.permits.contains_key(&permit), "its start's permit stands");
    // Handed over, the slot another launch's: its permit is taken back.
    let (mut sim, _, permit, open) = opening_on_screen();
    sim.pane_facts(1, |pane| pane.slot = Slot::Starting { open: CommandId { op: OpId(999), index: 0 } });
    assert!(matches!(sim.stage(1), Some(Stage::Opening { permit: None, handed: false, .. })), "{:?}", sim.stage(1));
    assert!(sim.state.permits.is_empty());
    assert!(matches!(admit(&mut sim, permit, 1, "/wt/kd-app-1"), Answer::Refused { refusal: Refusal::NotFound }));
    // The page refused the open: held, and not opened again.
    sim.send(Event::Answered { id: open.id, outcome: Outcome::Rejected { why: why("threw") } });
    assert_eq!(sim.stage(1), Some(&Stage::Held { cause: Hold::OpenFailed }));
    sim.pane_facts(1, |pane| pane.slot = Slot::Empty);
    assert_eq!(sim.cause(1), Cause::Failed);
    assert!(sim.steps(1).is_empty(), "{:?}", sim.steps(1));
    unmoved(&mut sim, |sim| sim.facts(|_| {}));
}

#[test]
fn an_admitted_launch_is_its_sessions_to_follow_and_its_pane_is_not_opened_again() {
    for after in ["not started", "appeared", "ended", "sessions gone"] {
        let (mut sim, _, permit, _) = opening_on_screen();
        let Answer::Admitted { attempt } = admit(&mut sim, permit, 1, "/wt/kd-app-1") else { panic!("{after}") };
        match after {
            "not started" => sim.send(Event::NotStarted { attempt }),
            "appeared" => {
                sim.appear(own(1), Some(attempt), Some("/wt/kd-app-1"));
            }
            "ended" => {
                let session = sim.appear(own(1), Some(attempt), Some("/wt/kd-app-1"));
                sim.send(Event::SessionEnded { session });
            }
            _ => sim.send(Event::SessionsGone),
        }
        // The page's word on the open comes last.
        sim.apply(|cmd| is_open(cmd) && for_pane(cmd, 1));
        assert!(matches!(sim.stage(1), Some(Stage::Started { attempt: started, .. }) if *started == attempt), "{after}: {:?}", sim.stage(1));
        unmoved(&mut sim, |sim| sim.facts(|_| {}));
        assert!(sim.steps(1).is_empty() && sim.state.permits.is_empty(), "{after}: {:?}", sim.steps(1));
    }
}

#[test]
fn a_seated_pane_is_owed_nothing_once_the_page_has_its_launch_and_neither_its_seat_said_again_nor_its_exit_opens_it_again() {
    let mut sim = Sim::starting(root_facts());
    let ask = sim.intent(resume_history());
    let plan = sim.pending_matching(|cmd| matches!(cmd, Cmd::PrepareResume { .. })).remove(0).id;
    sim.drive_leaving(&|cmd| matches!(cmd, Cmd::AddPane { .. }));
    let seat = sim.pending_matching(|cmd| matches!(cmd, Cmd::AddPane { .. })).remove(0);
    sim.drive();
    let Some(Answer::Accepted { minted, .. }) = sim.answer(ask) else { panic!("{:?}", sim.answer(ask)) };
    let pane = minted.panes[0].0;
    sim.facts(|facts| {
        facts.panes.insert(PaneId(pane), StartPane { conversation: Some(conversation()), plan: Some(plan), ..start_pane("1", "/wt/kd-app-1") });
    });
    for _ in 0..2 {
        sim.apply(|cmd| is_measure(cmd) && for_pane(cmd, pane));
    }
    let Some(Stage::Opening { launch, permit: Some(permit), handed: false }) = sim.stage(pane).cloned() else { panic!("{:?}", sim.stage(pane)) };
    assert_eq!(sim.row(pane).and_then(|row| row.debt), Some(Debt::Seated), "owed until the page has it");
    sim.apply(|cmd| is_open(cmd) && for_pane(cmd, pane));
    assert_eq!(sim.row(pane).and_then(|row| row.debt), None, "the page has it: owed nothing more");
    let Answer::Admitted { attempt } = admit(&mut sim, permit, pane, "/wt/kd-app-1") else { panic!("{:?}", sim.stage(pane)) };
    assert_eq!(sim.stage(pane), Some(&Stage::Started { launch: launch.clone(), attempt }));
    unmoved(&mut sim, |sim| sim.send(Event::Answered { id: seat.id, outcome: Outcome::Seated { revision: Some(Revision(sim.revision)), panes: vec![PaneId(pane)], remote: vec![] } }));
    // It runs, and ends as a launch does.
    let session = sim.appear(own(pane), Some(attempt), Some("/wt/kd-app-1"));
    sim.pane_facts(pane, |fact| fact.slot = Slot::Live { open: launch.open, session });
    assert_eq!(sim.cause(pane), Cause::Running);
    sim.send(Event::SessionEnded { session });
    sim.pane_facts(pane, |fact| fact.slot = Slot::Exited { open: launch.open, session: Some(session) });
    assert_eq!(sim.cause(pane), Cause::Exited);
    sim.drive();
    assert!(sim.steps(pane).is_empty(), "{:?}", sim.steps(pane));
    assert_eq!(sim.carried.iter().filter(|cmd| is_open(cmd)).count(), 1, "opened once");
}

#[test]
fn another_instance_of_a_pane_whose_launch_the_page_has_starts_anew_once_the_last_launch_is_over() {
    for admitted in [false, true] {
        let (mut sim, _, permit, _) = opening_on_screen();
        let attempt = if admitted {
            let Answer::Admitted { attempt } = admit(&mut sim, permit, 1, "/wt/kd-app-1") else { panic!() };
            Some(attempt)
        } else {
            sim.apply(|cmd| is_open(cmd) && for_pane(cmd, 1));
            None
        };
        let run = sim.row(1).map(|row| row.run);
        sim.pane_facts(1, |pane| {
            pane.instance = "ws-a#2".into();
            pane.plan = None;
        });
        assert!(sim.state.permits.is_empty(), "admitted: {admitted}: nothing more of the last instance's launch is let in");
        assert_ne!(sim.row(1).map(|row| row.run), run, "admitted: {admitted}: another attempt");
        if let Some(attempt) = attempt {
            assert_eq!(sim.cause(1), Cause::Busy, "its last launch not over yet");
            assert!(sim.steps(1).is_empty());
            sim.send(Event::NotStarted { attempt });
        } else {
            assert!(matches!(admit(&mut sim, permit, 1, "/wt/kd-app-1"), Answer::Refused { .. }), "the last instance's launch is not admitted");
        }
        let plans = sim.steps(1);
        assert!(matches!(&plans[..], [due] if matches!(&due.cmd, Cmd::PreparePlan { target, .. } if target.instance == "ws-a#2")), "admitted: {admitted}: {plans:?}");
    }
}

#[test]
fn a_second_measure_is_not_waited_out_once_its_permit_lapses_or_its_size_moves() {
    for case in ["lapsed", "size", "stale"] {
        let (mut sim, plan, permit) = leased_on_screen();
        let after = sim.steps(1).remove(0);
        assert!(matches!(after.cmd, Cmd::Measure { pass: Pass::After { .. }, .. }), "{after:?}");
        let seq = sim.state.starts.facts.as_ref().expect("facts").seq;
        let stale = Outcome::Start { result: StartResult::Stale { seq } };
        match case {
            "lapsed" => sim.send(Event::Timer(Timer::Permit { permit })),
            "size" => sim.pane_facts(1, |pane| pane.size_epoch = 2),
            _ => sim.send(Event::Answered { id: after.id, outcome: stale.clone() }),
        }
        let epoch = if case == "size" { 2 } else { 1 };
        assert!(sim.state.permits.is_empty() && permit_timers(&sim).is_empty(), "{case}: its permit goes back at once, its lapse with it");
        assert_eq!(sim.stage(1), Some(&Stage::Built { plan, mode: PlanMode::Fresh { choice: None } }), "{case}");
        let again = sim.steps(1);
        assert!(
            matches!(&again[..], [due] if due.id != after.id && matches!(due.cmd, Cmd::Measure { pass: Pass::Before, epoch: at, .. } if at == epoch)),
            "{case}: its measure under the permit taken back, measured anew from the first: {again:?}"
        );
        // The measure taken back, answered late: nothing moves.
        unmoved(&mut sim, |sim| sim.send(Event::Answered { id: after.id, outcome: stale.clone() }));
        unmoved(&mut sim, |sim| sim.send(Event::Answered { id: after.id, outcome: grid(132, 50, epoch) }));
        sim.apply(|cmd| is_measure(cmd) && for_pane(cmd, 1));
        assert!(matches!(sim.stage(1), Some(Stage::Leased { permit: anew, .. }) if *anew != permit), "{case}: let in anew: {:?}", sim.stage(1));
        assert!(sim.pending_matching(is_open).is_empty(), "{case}: never opened under the permit taken back");
    }
}

#[test]
fn handoff_survives_layout_changes_but_never_a_change_of_launch_owner() {
    for case in ["size", "screen", "remote", "folder", "plan", "assignment", "team"] {
      for handed in [false, true] {
        let (mut sim, _, permit, open) = opening_on_screen();
        if handed {
            sim.apply(|cmd| is_open(cmd) && for_pane(cmd, 1));
        }
        match case {
            "size" => sim.pane_facts(1, |pane| pane.size_epoch = 2),
            "screen" => sim.facts(|facts| facts.active = Some(elsewhere())),
            "remote" => sim.pane_facts(1, |pane| pane.remote = true),
            "assignment" => sim.pane_facts(1, |pane| pane.input += 1),
            "team" => sim.pane_facts(1, |pane| pane.team = team("r")),
            "plan" => sim.pane_facts(1, |pane| pane.plan = None),
            _ => sim.pane_facts(1, |pane| pane.cwd = Some(Dir::new("/wt/kd-app-2"))),
        }
        if handed && !matches!(case, "screen" | "size") {
            assert!(sim.state.permits.is_empty(), "{case}: owner lost");
            assert!(matches!(admit(&mut sim, permit, 1, "/wt/kd-app-1"), Answer::Refused { .. }));
            assert!(sim.state.attempts.is_empty() && sim.steps(1).is_empty(), "{case}: no second start");
        } else if handed {
            assert!(matches!(sim.stage(1), Some(Stage::Opening { permit: Some(held), handed: true, .. }) if *held == permit), "{case}: the page has it: {:?}", sim.stage(1));
            assert!(matches!(admit(&mut sim, permit, 1, "/wt/kd-app-1"), Answer::Admitted { .. }), "{case}: let in as it was handed over");
        } else {
            assert!(matches!(sim.stage(1), Some(Stage::Opening { permit: None, handed: false, .. })), "{case}: {:?}", sim.stage(1));
            assert!(sim.state.permits.is_empty() && permit_timers(&sim).is_empty(), "{case}: its permit taken back before the page has it");
            assert_eq!(sim.steps(1).iter().map(|due| due.id).collect::<Vec<_>>(), vec![open.id], "{case}: its open stays out, under its id");
            assert!(matches!(admit(&mut sim, permit, 1, "/wt/kd-app-1"), Answer::Refused { .. }), "{case}: not let in");
            // The page says it has it after all: still not let in.
            sim.apply(|cmd| is_open(cmd) && for_pane(cmd, 1));
            assert!(matches!(admit(&mut sim, permit, 1, "/wt/kd-app-1"), Answer::Refused { .. }), "{case}: handed over late");
        }
      }
    }
}

#[test]
fn only_a_failure_of_the_refused_open_frees_the_pane_for_reassignment() {
    let (mut sim, _, permit, open) = opening_on_screen();
    sim.apply(|cmd| is_open(cmd) && for_pane(cmd, 1));
    sim.pane_facts(1, |pane| pane.input += 1);
    assert!(matches!(admit(&mut sim, permit, 1, "/wt/kd-app-1"), Answer::Refused { .. }));
    sim.pane_facts(1, |pane| pane.slot = Slot::Failed { open: CommandId { index: open.id.index + 1, ..open.id } });
    assert!(matches!(sim.stage(1), Some(Stage::Opening { .. })));
    sim.pane_facts(1, |pane| pane.slot = Slot::Failed { open: open.id });
    assert!(matches!(sim.stage(1), Some(Stage::Held { cause: Hold::OpenFailed })));
    assert_eq!(status_of(&sim, 1), Some(AgentLifecycle::FailedToStart));
    assert!(sim.steps(1).is_empty() && sim.state.attempts.is_empty());
    let ask = sim.intent(assign(None));
    sim.drive_leaving(&assigning);
    assert_eq!(sim.pending_matching(assigning).len(), 1, "{:?}", sim.answer(ask));
}

#[test]
fn a_launch_turned_away_at_its_door_is_not_let_in_by_the_same_permit_later() {
    // A session of its own still alive when its launch knocks.
    let (mut sim, _, permit, open) = opening_on_screen();
    sim.apply(|cmd| is_open(cmd) && for_pane(cmd, 1));
    let session = sim.appear(own(1), None, Some("/wt/kd-app-1"));
    assert!(matches!(admit(&mut sim, permit, 1, "/wt/kd-app-1"), Answer::Refused { refusal: Refusal::Busy }));
    assert!(sim.state.permits.is_empty() && permit_timers(&sim).is_empty(), "its permit spent at the first knock");
    assert!(matches!(sim.stage(1), Some(Stage::Opening { permit: None, handed: true, .. })), "{:?}", sim.stage(1));
    sim.pane_facts(1, |pane| pane.slot = Slot::Failed { open: open.id });
    assert!(matches!(sim.stage(1), Some(Stage::Opening { .. })));
    sim.send(Event::SessionEnded { session });
    assert!(matches!(sim.stage(1), Some(Stage::Held { cause: Hold::OpenFailed })));
    assert!(matches!(admit(&mut sim, permit, 1, "/wt/kd-app-1"), Answer::Refused { refusal: Refusal::NotFound }), "a knock later finds none");
    assert!(sim.state.attempts.is_empty());
    // Failure before admission retires the permit without waiting for
    // its timer or a request that may never arrive.
    let (mut sim, _, permit, open) = opening_on_screen();
    sim.apply(|cmd| is_open(cmd) && for_pane(cmd, 1));
    sim.pane_facts(1, |pane| pane.slot = Slot::Failed { open: CommandId { index: open.id.index + 1, ..open.id } });
    assert!(sim.state.permits.contains_key(&permit));
    let ask = sim.intent(wake(1));
    assert_eq!(sim.refusal(ask), Some(Refusal::Busy));
    assert!(sim.state.permits.contains_key(&permit));
    sim.pane_facts(1, |pane| pane.slot = Slot::Failed { open: open.id });
    assert!(matches!(sim.stage(1), Some(Stage::Held { cause: Hold::OpenFailed })));
    assert!(sim.state.permits.is_empty() && permit_timers(&sim).is_empty());
    assert!(matches!(admit(&mut sim, permit, 1, "/wt/kd-app-1"), Answer::Refused { refusal: Refusal::NotFound }));
    // A knock that is not its launch's spends nothing.
    let (mut sim, _, permit, _) = opening_on_screen();
    assert!(matches!(admit(&mut sim, permit, 1, "/elsewhere"), Answer::Refused { refusal: Refusal::NotFound }), "another folder");
    assert!(matches!(admit(&mut sim, permit, 2, "/wt/kd-app-1"), Answer::Refused { refusal: Refusal::NotFound }), "another pane");
    assert!(sim.state.permits.contains_key(&permit), "its permit stands");
    assert!(matches!(admit(&mut sim, permit, 1, "/wt/kd-app-1"), Answer::Admitted { .. }));
}

#[test]
fn a_permit_that_lapses_while_its_pane_waits_on_something_else_lets_its_launch_in_no_more() {
    for case in ["sessions gone", "pane not shown"] {
        let (mut sim, _, permit, open) = opening_on_screen();
        match case {
            "sessions gone" => {
                sim.send(Event::SessionsGone);
                // Nothing is let in while they are gone: at once.
                assert!(sim.state.permits.is_empty() && permit_timers(&sim).is_empty(), "{case}");
            }
            _ => {
                sim.facts(|facts| {
                    facts.panes.remove(&PaneId(1));
                });
                sim.send(Event::Timer(Timer::Permit { permit }));
            }
        }
        assert!(matches!(sim.stage(1), Some(Stage::Opening { launch, permit: None, handed: false }) if launch.open == open.id), "{case}: {:?}", sim.stage(1));
        assert_eq!(sim.steps(1).iter().map(|due| due.id).collect::<Vec<_>>(), vec![open.id], "{case}: its open stays out, under its id");
        assert!(matches!(admit(&mut sim, permit, 1, "/wt/kd-app-1"), Answer::Refused { refusal: Refusal::NotFound }), "{case}");
    }
}

#[test]
fn a_pane_the_machine_brings_up_is_not_let_in_from_outside_and_other_launches_keep_their_door() {
    let mut sim = Sim::starting(start_facts());
    for owner in [own(1), LaunchOwner::Remote { pane: PaneId(3) }] {
        let ask = sim.next_ask();
        sim.send(Event::Lease { ask, lease: LeaseAsk::Launch { project: test_project_id(), owner: owner.clone(), dir: None } });
        assert_eq!(sim.refusal(ask), Some(Refusal::Busy), "{owner:?}: only its own start lets it in");
    }
    assert!(sim.state.permits.is_empty());
    let plugin = LaunchOwner::Plugin { plugin: "kit".into(), project: test_project_id() };
    let ask = sim.next_ask();
    sim.send(Event::Lease { ask, lease: LeaseAsk::Launch { project: test_project_id(), owner: plugin.clone(), dir: Some(Dir::new("/repo")) } });
    let Some(Answer::Leased { permit }) = sim.answer(ask) else { panic!("{:?}", sim.answer(ask)) };
    let ask = sim.next_ask();
    sim.send(Event::Admit { ask, permit, owner: plugin, dir: Some(Dir::new("/repo")) });
    assert!(matches!(sim.answer(ask), Some(Answer::Admitted { .. })), "{:?}", sim.answer(ask));
    let ask = sim.next_ask();
    sim.send(Event::Lease { ask, lease: LeaseAsk::Arm { project: test_project_id(), dir: Dir::new("/wt/kd-app-1") } });
    assert!(matches!(sim.answer(ask), Some(Answer::Leased { .. })), "{:?}", sim.answer(ask));
    // Booted without facts, a pane is let in and admitted at the door.
    let mut sim = Sim::booted();
    let Answer::Leased { permit } = lease(&mut sim, 1, "/wt/kd-app-1") else { panic!() };
    assert!(matches!(admit(&mut sim, permit, 1, "/wt/kd-app-1"), Answer::Admitted { .. }));
}

// ------------------------------------------------------------ an exit taken up

use crate::domain::command::RegistryResult;
use crate::domain::model::{ExitAction, ExitReport};

/// Pane 1's plan built and shown: measured twice, opened, admitted, its
/// session up.
fn run_up(sim: &mut Sim) -> (Launch, SessionId) {
    for _ in 0..2 {
        sim.apply(|cmd| is_measure(cmd) && for_pane(cmd, 1));
    }
    let Some(Stage::Opening { launch, permit: Some(permit), .. }) = sim.stage(1).cloned() else { panic!("{:?}", sim.stage(1)) };
    sim.apply(|cmd| is_open(cmd) && for_pane(cmd, 1));
    let Answer::Admitted { attempt } = admit(sim, permit, 1, "/wt/kd-app-1") else { panic!("{:?}", sim.stage(1)) };
    let session = sim.appear(own(1), Some(attempt), Some("/wt/kd-app-1"));
    sim.pane_facts(1, |pane| pane.slot = Slot::Live { open: launch.open, session });
    (launch, session)
}

/// Pane 1 on screen back to its conversation — by a restore, or by the
/// person — its launch running.
fn resumed_and_running(origin: WakeOrigin) -> (Sim, Launch, SessionId) {
    let mut sim = Sim::starting(start_facts());
    owe_launch(&mut sim, vec![PaneId(1)]);
    sim.facts(|facts| {
        on_screen(facts);
        let pane = facts.panes.get_mut(&PaneId(1)).expect("pane 1");
        pane.idle = StartIdle::Waking { origin, from: None };
        pane.conversation = Some(conversation());
    });
    sim.apply(|cmd| is_probe(cmd) && for_pane(cmd, 1));
    let plan = sim.steps(1).remove(0).id;
    sim.apply(|cmd| is_plan(cmd) && for_pane(cmd, 1));
    sim.apply(|cmd| is_wake(cmd) && for_pane(cmd, 1));
    sim.pane_facts(1, |pane| {
        pane.idle = StartIdle::Ready;
        pane.plan = Some(plan);
    });
    let (launch, session) = run_up(&mut sim);
    assert_eq!(launch.mode, resumed_by(origin));
    (sim, launch, session)
}

/// Pane 1 on screen started fresh, its launch running.
fn fresh_and_running() -> (Sim, Launch, SessionId) {
    let (mut sim, _) = built_on_screen(false);
    let (launch, session) = run_up(&mut sim);
    (sim, launch, session)
}

/// The same conversation, asked for once more.
fn once_more(origin: WakeOrigin) -> PlanMode {
    PlanMode::Resume { source: conversation(), origin, retry: true }
}

/// What the page reports of pane 1's launch ending: its code — none for a
/// signal — and the pane's own messages counted when it opened and now.
fn report(sim: &Sim, launch: &Launch, code: Option<i32>, postback_mark: u32, postbacks: u32) -> ExitReport {
    let run = sim.row(1).expect("its row").run;
    ExitReport { project: test_project_id(), pane: PaneId(1), run, open: launch.open, code, postback_mark, postbacks }
}

/// The one answer to an exit reported.
fn observe(sim: &mut Sim, report: &ExitReport) -> ExitAction {
    let ask = sim.next_ask();
    sim.send(Event::ExitObserved { ask, report: report.clone() });
    let Some(Answer::ExitObserved { action }) = sim.answer(ask) else { panic!("{:?}", sim.answer(ask)) };
    action
}

/// Pane 1's launch reported ended, and the one answer to it.
fn exit(sim: &mut Sim, launch: &Launch, code: Option<i32>, postback_mark: u32, postbacks: u32) -> ExitAction {
    let report = report(sim, launch, code, postback_mark, postbacks);
    observe(sim, &report)
}

/// Pane 1's process is over: its session ended, its slot shows the exit.
fn ended(sim: &mut Sim, launch: &Launch, session: SessionId) {
    sim.send(Event::SessionEnded { session });
    sim.pane_facts(1, |pane| pane.slot = Slot::Exited { open: launch.open, session: Some(session) });
}

fn is_registry(cmd: &Cmd) -> bool {
    matches!(cmd, Cmd::ReadRegistry { .. })
}

fn registry(result: RegistryResult) -> Outcome {
    Outcome::Start { result: StartResult::Registry { result } }
}

/// A launch's plan retired, or its slot let go of, for pane 1.
fn lets_go(cmd: &Cmd) -> bool {
    matches!(cmd, Cmd::Retire { pane: PaneId(1), .. } | Cmd::Release { pane: PaneId(1), .. })
}

/// Everything out for pane 1: its start's steps, and its slot let go of.
fn owed_to_one(sim: &Sim) -> Vec<Due> {
    sim.pending_matching(|cmd| for_pane(cmd, 1) || lets_go(cmd))
}

/// The replaced launch's plan retired, then its slot let go of — each only
/// while the slot is still that launch's — and the page shows it empty.
fn let_go(sim: &mut Sim, previous: &Launch) {
    let retire = owed_to_one(sim);
    assert!(matches!(&retire[..], [due] if due.cmd == Cmd::Retire { project: test_project_id(), pane: PaneId(1), expected_open: Some(previous.open) }), "{retire:?}");
    sim.apply(lets_go);
    let release = owed_to_one(sim);
    assert!(
        matches!(&release[..], [due] if due.cmd == Cmd::Release { project: test_project_id(), pane: PaneId(1), in_place: true, expected_open: Some(previous.open) }),
        "{release:?}"
    );
    sim.apply(lets_go);
    sim.pane_facts(1, |pane| pane.slot = Slot::Empty);
}

/// The replaced launch let go of, its process over: the new plan made, and
/// the pane run up from it.
fn relaunch(sim: &mut Sim, previous: &Launch) -> (Launch, SessionId) {
    let_go(sim, previous);
    let plans = sim.steps(1);
    let [plan] = &plans[..] else { panic!("{plans:?}") };
    assert!(is_plan(&plan.cmd), "{plan:?}");
    let plan = plan.id;
    sim.apply(|cmd| is_plan(cmd) && for_pane(cmd, 1));
    sim.pane_facts(1, |pane| pane.plan = Some(plan));
    run_up(sim)
}

#[test]
fn an_exit_is_taken_up_only_from_a_launch_that_came_back_to_its_conversation_and_said_nothing() {
    // (case, code, the pane's messages when it opened, and now)
    let cases = [
        ("no conversation carried on", Some(1), 0, 0),
        ("a fork's", Some(1), 0, 0),
        ("its own message", Some(1), 2, 3),
        ("another's message", Some(1), 2, 2),
        ("a clean exit", Some(0), 0, 0),
        ("a signal", None, 0, 0),
        ("a code", Some(1), 0, 0),
    ];
    for (case, code, mark, postbacks) in cases {
        let (mut sim, launch, session) = if case == "no conversation carried on" { fresh_and_running() } else { resumed_and_running(WakeOrigin::Manual) };
        if case == "a fork's" {
            // A conversation carried over by a fork is the fork's to bring back.
            if let Some(Stage::Started { launch, .. }) = sim.state.starts.rows.get_mut(&PaneId(1)).map(|row| &mut row.stage) {
                launch.mode = PlanMode::Fork;
            }
        }
        let launch = match sim.stage(1) {
            Some(Stage::Started { launch, .. }) => launch.clone(),
            _ => launch,
        };
        ended(&mut sim, &launch, session);
        let run = sim.row(1).expect("its row").run;
        let taken = matches!(case, "another's message" | "a signal" | "a code");
        let action = exit(&mut sim, &launch, code, mark, postbacks);
        assert_eq!(action, if taken { ExitAction::Handled } else { ExitAction::Leave }, "{case}");
        if taken {
            let row = sim.row(1).expect("its row");
            assert_ne!(row.run, run, "{case}: another attempt");
            assert_eq!(row.debt, Some(Debt::Recovery { previous: launch.open }), "{case}");
            let releasing = Stage::Releasing { previous: launch.open, source: Some(conversation()), input: 1, next: once_more(WakeOrigin::Manual), retired: false, released: false };
            assert_eq!(row.stage, releasing, "{case}");
            assert!(sim.pending_matching(is_registry).is_empty(), "{case}: asked for once more, the registry not read");
        } else {
            assert!(matches!(sim.stage(1), Some(Stage::Started { .. })), "{case}: {:?}", sim.stage(1));
            assert!(owed_to_one(&sim).is_empty(), "{case}: {:?}", owed_to_one(&sim));
            assert_eq!(sim.cause(1), Cause::Exited, "{case}");
            unmoved(&mut sim, |sim| sim.facts(|_| {}));
        }
    }
}

#[test]
fn a_conversation_the_person_asked_back_is_asked_for_once_more_and_a_second_failure_is_left_to_the_page() {
    let (mut sim, first, session) = resumed_and_running(WakeOrigin::Manual);
    ended(&mut sim, &first, session);
    assert_eq!(exit(&mut sim, &first, Some(1), 0, 0), ExitAction::Handled);
    let (second, session) = relaunch(&mut sim, &first);
    assert_eq!(second.mode, once_more(WakeOrigin::Manual));
    assert_eq!(sim.row(1).and_then(|row| row.debt), None, "the page has it: owed nothing more");
    ended(&mut sim, &second, session);
    assert_eq!(exit(&mut sim, &second, Some(1), 0, 0), ExitAction::Leave, "a second failure");
    assert!(owed_to_one(&sim).is_empty(), "{:?}", owed_to_one(&sim));
    assert_eq!(sim.carried.iter().filter(|cmd| is_open(cmd) && for_pane(cmd, 1)).count(), 2, "opened twice");
    assert!(sim.carried.iter().all(|cmd| !matches!(cmd, Cmd::SetWake { edit: WakeEdit::ClearConversation, .. })), "never started fresh by itself");
}

#[test]
fn a_restored_launch_that_ended_without_a_word_asks_the_registry_and_comes_back_as_it_says() {
    // A registry not read is one that does not know.
    let answers = [
        (registry(RegistryResult::Live), RegistryResult::Live),
        (registry(RegistryResult::Unknown), RegistryResult::Unknown),
        (Outcome::Rejected { why: why("threw") }, RegistryResult::Unknown),
        (registry(RegistryResult::Free), RegistryResult::Free),
        (registry(RegistryResult::NoRegistry), RegistryResult::NoRegistry),
    ];
    for (answer, result) in answers {
        for second in [false, true] {
            let label = format!("{answer:?}, second: {second}");
            let (mut sim, mut launch, mut session) = resumed_and_running(WakeOrigin::Restore);
            if second {
                ended(&mut sim, &launch, session);
                assert_eq!(exit(&mut sim, &launch, Some(1), 0, 0), ExitAction::Handled, "{label}");
                sim.reply(is_registry, registry(RegistryResult::Free));
                (launch, session) = relaunch(&mut sim, &launch);
                assert_eq!(launch.mode, once_more(WakeOrigin::Restore), "{label}");
            }
            ended(&mut sim, &launch, session);
            if second {
                assert_eq!(exit(&mut sim, &launch, Some(1), 0, 0), ExitAction::Leave);
                assert!(owed_to_one(&sim).is_empty());
                assert_eq!(status_of(&sim, 1), Some(AgentLifecycle::Exited));
                continue;
            }
            // Any code: a restore that said nothing did not come back.
            assert_eq!(exit(&mut sim, &launch, Some(0), 0, 0), ExitAction::Handled, "{label}: answered before the registry is read");
            assert_eq!(sim.stage(1), Some(&Stage::Registry { launch: launch.clone(), input: 1 }), "{label}");
            let reads = sim.steps(1);
            assert!(
                matches!(&reads[..], [due] if matches!(&due.cmd, Cmd::ReadRegistry { open, source, .. } if *open == launch.open && *source == conversation())),
                "{label}: {reads:?}"
            );
            unmoved(&mut sim, |sim| sim.facts(|_| {}));
            sim.send(Event::Answered { id: reads[0].id, outcome: answer.clone() });
            match result {
                RegistryResult::Live | RegistryResult::Unknown => {
                    assert_eq!(sim.stage(1), Some(&Stage::Held { cause: Hold::Occupied { registry: result, dismissed: false } }), "{label}");
                    assert_eq!(sim.cause(1), Cause::Occupied, "{label}");
                    assert!(owed_to_one(&sim).is_empty(), "{label}: {:?}", owed_to_one(&sim));
                    unmoved(&mut sim, |sim| sim.facts(|_| {}));
                    unmoved(&mut sim, |sim| sim.send(Event::Answered { id: reads[0].id, outcome: answer.clone() }));
                    assert!(sim.carried.iter().all(|cmd| !matches!(cmd, Cmd::SetWake { edit: WakeEdit::ClearConversation, .. })), "{label}: its conversation is kept");
                }
                RegistryResult::Free | RegistryResult::NoRegistry => {
                    let next = once_more(WakeOrigin::Restore);
                    let releasing = Stage::Releasing { previous: launch.open, source: Some(conversation()), input: 1, next: next.clone(), retired: false, released: false };
                    assert_eq!(sim.stage(1), Some(&releasing), "{label}");
                    assert_eq!(sim.row(1).and_then(|row| row.debt), Some(Debt::Recovery { previous: launch.open }), "{label}");
                    let_go(&mut sim, &launch);
                    let plans = sim.steps(1);
                    assert!(matches!(&plans[..], [due] if matches!(&due.cmd, Cmd::PreparePlan { mode, .. } if *mode == next)), "{label}: {plans:?}");
                }
            }
        }
    }
}

#[test]
fn an_exit_is_taken_up_whichever_comes_first_its_report_or_the_end_of_its_session() {
    for report_first in [true, false] {
        let (mut sim, launch, session) = resumed_and_running(WakeOrigin::Manual);
        sim.pane_facts(1, |pane| pane.slot = Slot::Exited { open: launch.open, session: Some(session) });
        if !report_first {
            sim.send(Event::SessionEnded { session });
        }
        assert_eq!(exit(&mut sim, &launch, Some(1), 0, 0), ExitAction::Handled, "report first: {report_first}");
        let_go(&mut sim, &launch);
        if report_first {
            assert_eq!(sim.cause(1), Cause::Busy, "its process is not over yet");
            assert!(owed_to_one(&sim).is_empty(), "{:?}", owed_to_one(&sim));
            unmoved(&mut sim, |sim| sim.facts(|_| {}));
            sim.send(Event::SessionEnded { session });
        }
        let plans = sim.steps(1);
        assert!(
            matches!(&plans[..], [due] if matches!(&due.cmd, Cmd::PreparePlan { mode, .. } if *mode == once_more(WakeOrigin::Manual))),
            "report first: {report_first}: {plans:?}"
        );
    }
}

#[test]
fn one_exit_reported_again_is_answered_as_it_was_and_moves_nothing() {
    for code in [Some(1), Some(0)] {
        let (mut sim, launch, session) = resumed_and_running(WakeOrigin::Manual);
        ended(&mut sim, &launch, session);
        let reported = report(&sim, &launch, code, 0, 0);
        let first = observe(&mut sim, &reported);
        assert_eq!(first, if code == Some(1) { ExitAction::Handled } else { ExitAction::Leave });
        unmoved(&mut sim, |sim| assert_eq!(observe(sim, &reported), first, "code: {code:?}"));
        if first == ExitAction::Handled {
            // Reported again once its replacement runs: the same answer, and
            // nothing more.
            relaunch(&mut sim, &launch);
            unmoved(&mut sim, |sim| assert_eq!(observe(sim, &reported), first));
        }
    }
}

#[test]
fn a_report_of_another_attempt_or_launch_is_neither_taken_nor_kept() {
    let (mut sim, first, session) = resumed_and_running(WakeOrigin::Restore);
    ended(&mut sim, &first, session);
    let ours = report(&sim, &first, Some(1), 0, 0);
    // Said before the right one: it keeps nothing the right one would meet.
    let stray = ExitReport { run: RunId(OpId(999)), ..ours.clone() };
    unmoved(&mut sim, |sim| assert_eq!(observe(sim, &stray), ExitAction::Leave));
    assert_eq!(observe(&mut sim, &ours), ExitAction::Handled, "taken, the stray report kept nothing");
    let older = ExitReport { open: CommandId { op: OpId(998), index: 0 }, ..ours.clone() };
    unmoved(&mut sim, |sim| assert_eq!(observe(sim, &older), ExitAction::Leave));
    unmoved(&mut sim, |sim| assert_eq!(observe(sim, &stray), ExitAction::Leave));
    unmoved(&mut sim, |sim| assert_eq!(observe(sim, &ours), ExitAction::Handled, "its own answer kept, not another's"));
    // Its replacement ends too: each exit taken keeps its answer.
    sim.reply(is_registry, registry(RegistryResult::Free));
    let (second, session) = relaunch(&mut sim, &first);
    ended(&mut sim, &second, session);
    let next = report(&sim, &second, Some(1), 0, 0);
    assert_eq!(observe(&mut sim, &next), ExitAction::Leave);
    unmoved(&mut sim, |sim| assert_eq!(observe(sim, &ours), ExitAction::Handled, "the first one's, said again: answered as it was"));
    unmoved(&mut sim, |sim| assert_eq!(observe(sim, &next), ExitAction::Leave, "the last one's answer stands"));
    unmoved(&mut sim, |sim| assert_eq!(observe(sim, &stray), ExitAction::Leave));
    assert!(owed_to_one(&sim).is_empty());
}

#[test]
fn a_pane_stopped_restarted_or_moved_while_its_registry_is_read_is_not_replaced() {
    let replaced = |cmd: &Cmd| matches!(cmd, Cmd::Retire { expected_open: Some(_), .. } | Cmd::Release { expected_open: Some(_), .. });
    let other = CommandId { op: OpId(999), index: 0 };
    for how in ["close", "close undone", "restart", "input", "conversation", "another launch", "stale", "stale, nothing newer"] {
        let (mut sim, launch, session) = resumed_and_running(WakeOrigin::Restore);
        ended(&mut sim, &launch, session);
        let reported = report(&sim, &launch, Some(0), 0, 0);
        assert_eq!(observe(&mut sim, &reported), ExitAction::Handled, "{how}");
        let read = sim.steps(1).remove(0);
        assert!(is_registry(&read.cmd), "{how}: {read:?}");
        match how {
            // Its entry not on disk yet.
            "close" | "close undone" => {
                sim.close(close_agent(1));
            }
            "restart" => {
                let ask = sim.intent(sim.restart_request(PaneId(1), RestartMode::Resume));
                assert_eq!(sim.refusal(ask), Some(Refusal::Busy));
                assert_eq!(sim.steps(1)[0].id, read.id);
                continue;
            }
            "input" => sim.pane_facts(1, |pane| pane.input = 2),
            "conversation" => sim.pane_facts(1, |pane| {
                pane.input = 2;
                pane.conversation = Some(SessionKey { agent: "cli-a".into(), session: "s-2".into() });
            }),
            "another launch" => sim.pane_facts(1, |pane| pane.slot = Slot::Starting { open: other }),
            // The page saw it move before the machine did.
            _ => {}
        }
        // A move takes the read back before its answer.
        let moved = matches!(how, "input" | "conversation" | "another launch");
        let stale = how.starts_with("stale");
        assert_eq!(sim.pending_matching(is_registry).is_empty(), moved, "{how}");
        assert_eq!(sim.cause(1) == Cause::InFlight, stale, "{how}: {:?}", sim.cause(1));
        let seq = sim.state.starts.facts.as_ref().expect("facts").seq;
        let answer = match how {
            "stale" => Outcome::Start { result: StartResult::Stale { seq: seq + 1 } },
            "stale, nothing newer" => Outcome::Start { result: StartResult::Stale { seq } },
            // Said of the old launch: the new one's slot is not taken for it.
            "another launch" => registry(RegistryResult::Live),
            _ => registry(RegistryResult::Free),
        };
        if moved {
            unmoved(&mut sim, |sim| sim.send(Event::Answered { id: read.id, outcome: answer }));
        } else {
            sim.send(Event::Answered { id: read.id, outcome: answer });
        }
        if how == "stale" {
            // The facts that show what moved.
            sim.pane_facts(1, |pane| pane.input = 2);
        }
        assert!(sim.pending_matching(replaced).is_empty() && !sim.carried.iter().any(replaced), "{how}: not replaced");
        assert!(!matches!(sim.row(1).and_then(|row| row.debt), Some(Debt::Recovery { .. })), "{how}");
        match how {
            "close" => {
                assert_eq!(sim.cause(1), Cause::Leaving, "nothing more is asked while it is taken down");
                assert!(owed_to_one(&sim).is_empty(), "{:?}", owed_to_one(&sim));
                sim.flush_journals();
                assert_eq!(sim.row(1), None, "taken down: its start goes");
                assert_eq!(observe(&mut sim, &reported), ExitAction::Leave, "a stopped launch is not taken up");
            }
            "close undone" => {
                let Some(Effect::WriteJournal { op, attempt, .. }) = sim.owed().into_iter().find(|effect| matches!(effect, Effect::WriteJournal { .. })) else { panic!("its entry") };
                sim.send(Event::JournalWritten { op, attempt, result: Err("disk full".into()) });
                let Some(Effect::RemoveJournal { attempt, .. }) = sim.owed().into_iter().find(|effect| matches!(effect, Effect::RemoveJournal { .. })) else { panic!("a rollback") };
                sim.send(Event::JournalRemoved { op, attempt, result: Ok(()) });
                let reads = sim.steps(1);
                assert!(matches!(&reads[..], [due] if is_registry(&due.cmd) && due.id != read.id), "the registry asked again: {reads:?}");
            }
            _ => {
                let held = Stage::Held { cause: Hold::Choose { mode: resumed_by(WakeOrigin::Restore) } };
                assert_eq!(sim.stage(1), Some(&held), "{how}: the person's to bring back");
                if how == "another launch" {
                    assert_eq!(shown_as(&sim, 1), Some((AgentLifecycle::Starting, Cause::Choose)), "the new launch shown, not the old one's registry");
                }
                assert!(owed_to_one(&sim).is_empty(), "{how}: {:?}", owed_to_one(&sim));
                unmoved(&mut sim, |sim| sim.facts(|_| {}));
                // Its slot let go of later: still nothing starts by itself.
                sim.pane_facts(1, |pane| pane.slot = Slot::Empty);
                assert!(owed_to_one(&sim).is_empty(), "{how}: {:?}", owed_to_one(&sim));
            }
        }
    }
}

#[test]
fn a_recovery_lets_go_only_of_its_own_launchs_slot_and_a_late_answer_moves_nothing() {
    // A restart cannot preempt recovery. A pane that moves withdraws it.
    let (mut sim, launch, session) = resumed_and_running(WakeOrigin::Manual);
    ended(&mut sim, &launch, session);
    assert_eq!(exit(&mut sim, &launch, Some(1), 0, 0), ExitAction::Handled);
    sim.apply(lets_go);
    let release = owed_to_one(&sim).remove(0);
    assert!(matches!(release.cmd, Cmd::Release { expected_open: Some(open), .. } if open == launch.open), "{release:?}");
    let ask = sim.intent(sim.restart_request(PaneId(1), RestartMode::Resume));
    assert_eq!(sim.refusal(ask), Some(Refusal::Busy));
    assert_eq!(owed_to_one(&sim)[0].id, release.id);
    sim.pane_facts(1, |fact| fact.input += 1);
    unmoved(&mut sim, |sim| sim.send(Event::Answered { id: release.id, outcome: Outcome::Applied { revision: None } }));
    // Its plan or its slot refused by their owner, or the slot another
    // launch's: the attempt is the person's, and nothing else is let go of
    // or made — not once the slot shows empty either.
    let other = CommandId { op: OpId(999), index: 0 };
    for case in ["retire refused", "retire refused, the pane not shown", "retire refused, the pane shown again as another instance", "release refused", "another launch's"] {
        let (mut sim, launch, session) = resumed_and_running(WakeOrigin::Manual);
        ended(&mut sim, &launch, session);
        let first_run = sim.row(1).expect("its row").run;
        assert_eq!(exit(&mut sim, &launch, Some(1), 0, 0), ExitAction::Handled);
        match case {
            "retire refused" => sim.reply(lets_go, Outcome::Rejected { why: why("not its launch") }),
            "retire refused, the pane not shown" | "retire refused, the pane shown again as another instance" => {
                let mut shown = sim.state.starts.facts.as_ref().and_then(|facts| facts.panes.get(&PaneId(1))).cloned().expect("pane 1");
                sim.facts(|facts| {
                    facts.panes.remove(&PaneId(1));
                });
                // An exit taken is answered as it was, whatever the facts
                // show of its pane.
                let reported = ExitReport { run: first_run, ..report(&sim, &launch, Some(1), 0, 0) };
                unmoved(&mut sim, |sim| assert_eq!(observe(sim, &reported), ExitAction::Handled, "{case}"));
                sim.reply(lets_go, Outcome::Rejected { why: why("not its launch") });
                if case.ends_with("another instance") {
                    // Another instance is another start, not the refusal's.
                    shown.instance = "ws-a#2".into();
                    shown.slot = Slot::Empty;
                    sim.facts(|facts| {
                        facts.panes.insert(PaneId(1), shown);
                    });
                    assert!(!matches!(sim.stage(1), Some(Stage::Held { .. })), "{case}: {:?}", sim.stage(1));
                    assert_eq!(sim.row(1).and_then(|row| row.debt), None, "{case}");
                    continue;
                }
                // The same instance shown again: the refusal stands.
                sim.facts(|facts| {
                    facts.panes.insert(PaneId(1), shown);
                });
            }
            "release refused" => {
                sim.apply(lets_go);
                sim.reply(lets_go, Outcome::Rejected { why: why("not its launch") });
            }
            _ => {
                sim.apply(lets_go);
                sim.apply(lets_go);
                // Let go of, the slot still shown as it was: a newer set of
                // facts asks nothing again.
                sim.facts(|_| {});
                assert!(owed_to_one(&sim).is_empty(), "{:?}", owed_to_one(&sim));
                sim.pane_facts(1, |pane| pane.slot = Slot::Starting { open: other });
            }
        }
        assert_eq!(sim.stage(1), Some(&Stage::Held { cause: Hold::Choose { mode: once_more(WakeOrigin::Manual) } }), "{case}");
        assert_eq!(sim.row(1).and_then(|row| row.debt), None, "{case}");
        assert!(owed_to_one(&sim).is_empty(), "{case}: {:?}", owed_to_one(&sim));
        let reported = report(&sim, &launch, Some(1), 0, 0);
        unmoved(&mut sim, |sim| assert_eq!(observe(sim, &ExitReport { run: first_run, ..reported }), ExitAction::Handled, "{case}: said again, answered as it was"));
        let released = |cmd: &&Cmd| matches!(cmd, Cmd::Release { expected_open: Some(open), .. } if *open == launch.open);
        assert_eq!(sim.carried.iter().filter(released).count(), usize::from(case == "another launch's"), "{case}");
        unmoved(&mut sim, |sim| sim.facts(|_| {}));
        sim.pane_facts(1, |pane| pane.slot = Slot::Empty);
        assert!(owed_to_one(&sim).is_empty(), "{case}: {:?}", owed_to_one(&sim));
    }
}

#[test]
fn a_launch_that_ends_before_the_facts_show_its_slot_is_still_let_go_of_before_it_is_replaced() {
    let (mut sim, launch, session) = resumed_and_running(WakeOrigin::Manual);
    // The facts have not caught up with the page: its slot reads empty.
    sim.pane_facts(1, |pane| pane.slot = Slot::Empty);
    sim.send(Event::SessionEnded { session });
    assert_eq!(exit(&mut sim, &launch, Some(1), 0, 0), ExitAction::Handled);
    // Retired, then let go of, each named by the old launch — never planned
    // on an empty slot alone.
    let retire = owed_to_one(&sim);
    assert!(matches!(&retire[..], [due] if matches!(due.cmd, Cmd::Retire { expected_open: Some(open), .. } if open == launch.open)), "{retire:?}");
    sim.apply(lets_go);
    let release = owed_to_one(&sim);
    assert!(matches!(&release[..], [due] if matches!(due.cmd, Cmd::Release { expected_open: Some(open), .. } if open == launch.open)), "{release:?}");
    // Let go of, the slot shown empty already: the facts, the same, are not
    // sent again, and nothing waits for them.
    sim.apply(lets_go);
    let plans = sim.steps(1);
    assert!(matches!(&plans[..], [due] if matches!(&due.cmd, Cmd::PreparePlan { mode, .. } if *mode == once_more(WakeOrigin::Manual))), "{plans:?}");
}

#[test]
fn a_retry_never_switches_conversation_when_the_binding_changes_during_release_or_planning() {
    for when in ["retiring", "releasing", "planning"] {
        let (mut sim, first, session) = resumed_and_running(WakeOrigin::Restore);
        ended(&mut sim, &first, session);
        assert_eq!(exit(&mut sim, &first, Some(1), 0, 0), ExitAction::Handled);
        sim.reply(is_registry, registry(RegistryResult::Free));
        if when == "planning" {
            let_go(&mut sim, &first);
        } else if when == "releasing" {
            sim.apply(|cmd| matches!(cmd, Cmd::Retire { .. }));
        }
        let out = owed_to_one(&sim).remove(0);
        sim.pane_facts(1, |pane| {
            pane.input = 2;
            pane.conversation = Some(SessionKey { agent: "cli-a".into(), session: "s-2".into() });
        });
        assert_eq!(sim.stage(1), Some(&Stage::Held { cause: Hold::Choose { mode: once_more(WakeOrigin::Restore) } }), "{when}");
        assert_eq!(sim.row(1).and_then(|row| row.debt), None, "{when}");
        assert!(owed_to_one(&sim).is_empty(), "{when}");
        unmoved(&mut sim, |sim| sim.send(Event::Answered { id: out.id, outcome: Outcome::Applied { revision: None } }));
        unmoved(&mut sim, |sim| sim.facts(|_| {}));
        assert!(sim.carried.iter().all(|cmd| !matches!(cmd, Cmd::SetWake { edit: WakeEdit::ClearConversation, .. })));
    }
}

#[test]
fn a_replacement_plan_for_a_conversation_the_pane_no_longer_has_waits_for_the_person() {
    let (mut sim, launch, session) = resumed_and_running(WakeOrigin::Manual);
    ended(&mut sim, &launch, session);
    assert_eq!(exit(&mut sim, &launch, Some(1), 0, 0), ExitAction::Handled);
    let_go(&mut sim, &launch);
    assert!(matches!(&sim.steps(1)[..], [due] if is_plan(&due.cmd)), "{:?}", sim.steps(1));
    sim.pane_facts(1, |pane| {
        pane.input = 2;
        pane.conversation = Some(SessionKey { agent: "cli-a".into(), session: "s-2".into() });
    });
    assert_eq!(sim.stage(1), Some(&Stage::Held { cause: Hold::Choose { mode: once_more(WakeOrigin::Manual) } }));
    assert_eq!(sim.row(1).and_then(|row| row.debt), None);
    assert!(owed_to_one(&sim).is_empty(), "never started fresh by itself: {:?}", owed_to_one(&sim));
    unmoved(&mut sim, |sim| sim.facts(|_| {}));
}

#[test]
fn a_replacement_whose_plan_failed_waits_for_the_person_and_is_made_again_only_for_the_pane_as_it_failed() {
    for (result, moved) in [(PlanResult::Unavailable, ""), (PlanResult::Failed, ""), (PlanResult::Failed, "input"), (PlanResult::Failed, "conversation")] {
        let (mut sim, launch, session) = resumed_and_running(WakeOrigin::Restore);
        ended(&mut sim, &launch, session);
        assert_eq!(exit(&mut sim, &launch, Some(1), 0, 0), ExitAction::Handled);
        sim.reply(is_registry, registry(RegistryResult::Free));
        let_go(&mut sim, &launch);
        let again = once_more(WakeOrigin::Restore);
        let plan = sim.steps(1).remove(0);
        sim.send(Event::Answered { id: plan.id, outcome: prepared(result.clone()) });
        assert_eq!(plan_failed_in(&sim, 1), Some(&again), "{result:?}: not started fresh");
        assert_eq!(sim.cause(1), Cause::PlanFailed);
        assert!(owed_to_one(&sim).is_empty(), "{result:?}: {:?}", owed_to_one(&sim));
        unmoved(&mut sim, |sim| sim.facts(|_| {}));
        unmoved(&mut sim, |sim| sim.send(Event::Answered { id: plan.id, outcome: prepared(result.clone()) }));
        match moved {
            "input" => sim.pane_facts(1, |pane| pane.input = 2),
            "conversation" => sim.pane_facts(1, |pane| {
                pane.input = 2;
                pane.conversation = Some(SessionKey { agent: "cli-a".into(), session: "s-2".into() });
            }),
            _ => {}
        }
        assert_eq!(plan_failed_in(&sim, 1), Some(&again), "{result:?} {moved}: still held");
        // A retry offered only where asking would take it.
        assert_eq!(view(&sim, 1).map(|view| view.cause), Some(if moved.is_empty() { Cause::PlanFailed } else { Cause::Choose }), "{result:?} {moved}");
        let run = sim.row(1).map(|row| row.run).expect("its row");
        let retry = sim.intent(retry_of(&sim, 1, run));
        let plans = sim.steps(1);
        if moved.is_empty() {
            assert!(matches!(sim.answer(retry), Some(Answer::Accepted { .. })), "{result:?}: {:?}", sim.answer(retry));
            assert!(matches!(&plans[..], [due] if matches!(&due.cmd, Cmd::PreparePlan { mode, .. } if *mode == again)), "{result:?}: {plans:?}");
        } else {
            assert_eq!(sim.refusal(retry), Some(Refusal::NotFound), "{moved}: the person chooses anew");
            let ask = sim.intent(wake(1));
            assert_eq!(sim.refusal(ask), Some(Refusal::Busy), "{moved}: Wake cannot bypass the choice");
            assert!(plans.is_empty(), "{moved}: neither the old way nor fresh: {plans:?}");
        }
    }
}

#[test]
fn a_recovery_goes_on_off_screen_until_the_page_has_its_launch() {
    let (mut sim, launch, session) = resumed_and_running(WakeOrigin::Manual);
    sim.facts(|facts| facts.active = Some(elsewhere()));
    ended(&mut sim, &launch, session);
    assert_eq!(exit(&mut sim, &launch, None, 0, 0), ExitAction::Handled);
    let (second, session) = relaunch(&mut sim, &launch);
    assert_eq!(second.mode, once_more(WakeOrigin::Manual));
    assert_eq!(sim.row(1).and_then(|row| row.debt), None, "the page has it: owed nothing more");
    ended(&mut sim, &second, session);
    assert_eq!(exit(&mut sim, &second, Some(1), 0, 0), ExitAction::Leave, "a second failure");
    assert!(owed_to_one(&sim).is_empty(), "{:?}", owed_to_one(&sim));
}

#[test]
fn closing_the_offer_for_a_conversation_in_use_elsewhere_launches_nothing() {
    let (mut sim, launch, session) = resumed_and_running(WakeOrigin::Restore);
    ended(&mut sim, &launch, session);
    assert_eq!(exit(&mut sim, &launch, Some(0), 0, 0), ExitAction::Handled);
    sim.reply(is_registry, registry(RegistryResult::Live));
    assert_eq!(sim.cause(1), Cause::Occupied, "shown over its exit");
    let run = view(&sim, 1).and_then(|view| view.run).expect("its attempt");
    // Another attempt's offer is not this one.
    let other = sim.intent(Intent::DismissOccupied { project: test_project_id(), pane: PaneId(1), run: RunId(OpId(999)) });
    assert_eq!(sim.refusal(other), Some(Refusal::NotFound));
    assert_eq!(view(&sim, 1).and_then(|view| view.occupied), Some(RegistryResult::Live));
    // The offer closed: no longer shown, the pane down over its exit.
    let closed = sim.intent(Intent::DismissOccupied { project: test_project_id(), pane: PaneId(1), run });
    assert!(matches!(sim.answer(closed), Some(Answer::Accepted { .. })), "{:?}", sim.answer(closed));
    let shown = view(&sim, 1).expect("shown");
    assert_eq!((shown.status, shown.cause, shown.occupied), (AgentLifecycle::Exited, Cause::Exited, None));
    let again = sim.intent(Intent::DismissOccupied { project: test_project_id(), pane: PaneId(1), run });
    assert!(matches!(sim.answer(again), Some(Answer::Accepted { .. })), "closed again: as it was");
    // The slot let go of by the page: still the person's to choose.
    sim.pane_facts(1, |pane| pane.slot = Slot::Empty);
    assert_eq!(sim.cause(1), Cause::Exited);
    assert!(owed_to_one(&sim).is_empty(), "{:?}", owed_to_one(&sim));
    unmoved(&mut sim, |sim| sim.facts(|_| {}));
    sim.facts(|facts| facts.active = Some(elsewhere()));
    sim.facts(on_screen);
    assert!(owed_to_one(&sim).is_empty(), "{:?}", owed_to_one(&sim));
    assert_eq!(sim.carried.iter().filter(|cmd| is_plan(cmd) && for_pane(cmd, 1)).count(), 1, "its plan made once");
}

// ------------------------------------------------------- what the page is shown of the starts

use super::start::{AgentLifecycle, StartView};

/// Pane `pane` as the page is shown it.
fn view(sim: &Sim, pane: u64) -> Option<StartView> {
    snapshot(&sim.state).starts.and_then(|starts| starts.panes.get(&PaneId(pane)).cloned())
}

fn status_of(sim: &Sim, pane: u64) -> Option<AgentLifecycle> {
    view(sim, pane).map(|view| view.status)
}

fn shown_as(sim: &Sim, pane: u64) -> Option<(AgentLifecycle, Cause)> {
    view(sim, pane).map(|view| (view.status, view.cause))
}

fn live(sim: &mut Sim, pane: u64) -> Slot {
    let session = sim.appear(own(pane), None, Some("/wt/kd-app-1"));
    Slot::Live { open: CommandId { op: OpId(90), index: 0 }, session }
}

/// The fixture's panes off screen, one of them running there.
fn shown_starts() -> super::start::StartProjection {
    let mut sim = Sim::starting(start_facts());
    let slot = live(&mut sim, 2);
    sim.pane_facts(2, |pane| pane.slot = slot);
    snapshot(&sim.state).starts.expect("shown")
}

#[test]
fn the_starts_are_shown_once_the_handshake_brings_facts_and_an_older_snapshot_reads_without_them() {
    assert_eq!(snapshot(&Sim::booted().state).starts, None, "the page brings its panes up itself");
    let sim = Sim::starting(start_facts());
    let starts = snapshot(&sim.state).starts.expect("shown");
    assert_eq!(starts.seq, sim.state.starts.facts.as_ref().expect("facts").seq);
    assert!([1, 2, 3].iter().all(|&pane| starts.panes.contains_key(&PaneId(pane))), "{starts:?}");
    let mut old = serde_json::to_value(snapshot(&sim.state)).unwrap();
    old.as_object_mut().unwrap().remove("starts").expect("a snapshot says its starts");
    let read: Snapshot = serde_json::from_value(old).unwrap();
    assert_eq!(read.starts, None);
}

#[test]
fn running_requires_the_current_launch_and_a_matching_host_session_in_either_order() {
    for page_first in [true, false] {
        let (mut sim, _, permit, opening) = opening_on_screen();
        sim.apply(|cmd| is_open(cmd) && for_pane(cmd, 1));
        let Answer::Admitted { attempt } = admit(&mut sim, permit, 1, "/wt/kd-app-1") else { panic!() };
        let open = opening.id;
        let session = SessionId(12);
        let running = |sim: &Sim| snapshot(&sim.state).starts.unwrap().running_teams;
        let page = |sim: &mut Sim| sim.pane_facts(1, |fact| fact.slot = Slot::Live { open, session });
        let host = |sim: &mut Sim| sim.send(Event::SessionAppeared { session, attempt: Some(attempt), owner: own(1), dir: Some(Dir::new("/wt/kd-app-1")) });
        if page_first { page(&mut sim) } else { host(&mut sim) }
        assert!(running(&sim).is_empty());
        assert_ne!(status_of(&sim, 1), Some(AgentLifecycle::Running));
        if page_first { host(&mut sim) } else { page(&mut sim) }
        assert_eq!(running(&sim), BTreeMap::from([(team("1"), vec![PaneId(1)])]));
        sim.pane_facts(2, |fact| fact.slot = Slot::Live { open, session });
        assert_ne!(status_of(&sim, 2), Some(AgentLifecycle::Running));
        sim.pane_facts(1, |fact| fact.slot = Slot::Live { open: CommandId { op: OpId(999), index: 0 }, session });
        assert!(running(&sim).is_empty());
        page(&mut sim);
        assert_eq!(status_of(&sim, 1), Some(AgentLifecycle::Running));
        sim.pane_facts(1, |fact| fact.instance = "replacement".into());
        assert_ne!(status_of(&sim, 1), Some(AgentLifecycle::Running));
        let stale = sim.appear(own(1), Some(AttemptId(99)), Some("/wt/kd-app-1"));
        sim.pane_facts(1, |fact| fact.slot = Slot::Live { open, session: stale });
        assert!(running(&sim).is_empty());
    }
}

#[test]
fn only_teams_with_a_running_member_are_shown_as_running_even_off_screen() {
    let mut sim = Sim::starting(start_facts());
    let running = |sim: &Sim| snapshot(&sim.state).starts.expect("shown").running_teams;
    assert!(running(&sim).is_empty());
    let first = sim.appear(own(1), None, Some("/wt/kd-app-1"));
    let second = sim.appear(own(2), None, Some("/wt/kd-app-1"));
    let slot = |op, session| Slot::Live { open: CommandId { op: OpId(op), index: 0 }, session };
    sim.facts(|facts| {
        facts.panes.get_mut(&PaneId(1)).unwrap().slot = slot(90, first);
        facts.panes.get_mut(&PaneId(2)).unwrap().slot = slot(91, second);
        facts.panes.get_mut(&PaneId(3)).unwrap().slot = Slot::Starting { open: CommandId { op: OpId(92), index: 0 } };
    });
    assert_eq!(running(&sim), BTreeMap::from([(team("1"), vec![PaneId(1), PaneId(2)])]));
    sim.send(Event::SessionEnded { session: first });
    assert_eq!(running(&sim), BTreeMap::from([(team("1"), vec![PaneId(2)])]));
    let third = sim.appear(own(3), None, Some("/repo"));
    sim.pane_facts(3, |pane| pane.slot = slot(92, third));
    assert_eq!(running(&sim), BTreeMap::from([(team("1"), vec![PaneId(2)]), (team("r"), vec![PaneId(3)])]));
    sim.send(Event::SessionEnded { session: third });
    sim.intent(Intent::Suspend { project: test_project_id(), pane: PaneId(2) });
    assert!(running(&sim).is_empty(), "suspending the last running member hides its team before the slot clears");
}

#[test]
fn a_pane_reads_as_reachable_by_what_takes_it_down_first_then_by_its_slot_then_by_why_it_waits() {
    // Off screen: owed nothing and empty, its project closed; running
    // there, running.
    let mut sim = Sim::starting(start_facts());
    let slot = live(&mut sim, 2);
    sim.pane_facts(2, |pane| pane.slot = slot);
    assert_eq!(shown_as(&sim, 1), Some((AgentLifecycle::ProjectClosed, Cause::Inactive)));
    assert_eq!(status_of(&sim, 2), Some(AgentLifecycle::Running));
    // Its slot over why it waits.
    sim.facts(|facts| {
        facts.panes.get_mut(&PaneId(1)).expect("pane 1").slot = Slot::Exited { open: CommandId { op: OpId(91), index: 0 }, session: None };
        facts.panes.get_mut(&PaneId(2)).expect("pane 2").slot = Slot::Failed { open: CommandId { op: OpId(90), index: 0 } };
        facts.panes.get_mut(&PaneId(3)).expect("pane 3").slot = Slot::Starting { open: CommandId { op: OpId(92), index: 0 } };
    });
    assert_eq!(status_of(&sim, 1), Some(AgentLifecycle::Exited));
    assert_eq!(status_of(&sim, 2), Some(AgentLifecycle::FailedToStart));
    assert_eq!(status_of(&sim, 3), Some(AgentLifecycle::Starting));
    // What holds its agent itself shows over its slot: gone from the
    // catalog while it runs, put down over its last exit.
    let mut sim = Sim::starting(start_facts());
    let slot = live(&mut sim, 2);
    sim.facts(|facts| {
        let pane = facts.panes.get_mut(&PaneId(2)).expect("pane 2");
        pane.slot = slot;
        pane.available = false;
        let pane = facts.panes.get_mut(&PaneId(1)).expect("pane 1");
        pane.slot = Slot::Exited { open: CommandId { op: OpId(91), index: 0 }, session: None };
        pane.idle = StartIdle::Parked;
    });
    assert_eq!(status_of(&sim, 2), Some(AgentLifecycle::AgentUnavailable));
    assert_eq!(status_of(&sim, 1), Some(AgentLifecycle::Stopped));
    sim.facts(|facts| facts.catalog_ready = false);
    assert_eq!(status_of(&sim, 2), Some(AgentLifecycle::Running), "not said gone before the catalog is read");
    // No agent is unavailable before the catalog is read.
    let mut sim = Sim::starting(start_facts());
    sim.facts(|facts| {
        facts.catalog_ready = false;
        facts.panes.get_mut(&PaneId(1)).expect("pane 1").available = false;
    });
    assert_eq!(shown_as(&sim, 1), Some((AgentLifecycle::Starting, Cause::Catalog)));
    sim.facts(|facts| facts.catalog_ready = true);
    assert_eq!(shown_as(&sim, 1), Some((AgentLifecycle::AgentUnavailable, Cause::AgentUnavailable)));
    // Put down.
    let mut sim = Sim::starting(start_facts());
    sim.facts(|facts| {
        on_screen(facts);
        facts.panes.get_mut(&PaneId(1)).expect("pane 1").idle = StartIdle::Parked;
    });
    assert_eq!(shown_as(&sim, 1), Some((AgentLifecycle::Stopped, Cause::Parked)));
    // An archive known shows over a process still running, before its
    // panes are marked.
    let mut sim = Sim::starting(start_facts());
    let slot = live(&mut sim, 2);
    sim.pane_facts(2, |pane| pane.slot = slot);
    sim.intent(Intent::Archive { project: test_project_id() });
    assert!(sim.pending_matching(|cmd| matches!(cmd, Cmd::MarkArchived { .. })).is_empty());
    assert_eq!(shown_as(&sim, 2), Some((AgentLifecycle::ProjectArchived, Cause::Archived)));
    // ...and over what every pane waits on: why a wake is not offered.
    sim.facts(|facts| facts.catalog_ready = false);
    let shown = view(&sim, 2).expect("shown");
    assert_eq!((shown.status, shown.cause, shown.actions.can_wake), (AgentLifecycle::ProjectArchived, Cause::Archived, false));
    // ...and over a launch of its own still running, before the archive is
    // journaled.
    let (mut sim, _, _) = fresh_and_running();
    sim.intent(Intent::Archive { project: test_project_id() });
    sim.facts(|facts| facts.catalog_ready = false);
    let shown = view(&sim, 1).expect("shown");
    assert_eq!((shown.status, shown.cause, shown.actions.can_wake), (AgentLifecycle::ProjectArchived, Cause::Archived, false));
    // Taken down while its process still runs.
    let mut sim = Sim::starting(start_facts());
    let slot = live(&mut sim, 2);
    sim.pane_facts(2, |pane| pane.slot = slot);
    sim.close(close_agent(2));
    assert_eq!(status_of(&sim, 2), Some(AgentLifecycle::Closing));
    // Gone with its project — the one on screen, a process still shown
    // running: no entry, whatever the facts still say.
    let mut sim = Sim::starting(start_facts());
    let slot = live(&mut sim, 2);
    sim.facts(|facts| {
        on_screen(facts);
        facts.panes.get_mut(&PaneId(2)).expect("pane 2").slot = slot;
    });
    sim.close(close_project());
    sim.drive();
    assert_eq!(view(&sim, 2), None);
    sim.facts(|facts| facts.catalog_ready = false);
    assert_eq!(view(&sim, 2), None);
    // Gone: no entry, whatever the facts still say.
    let mut sim = Sim::starting(start_facts());
    sim.close(close_agent(1));
    sim.drive();
    assert_eq!(view(&sim, 1), None);
    sim.facts(|facts| {
        facts.panes.remove(&PaneId(1));
    });
    assert_eq!(view(&sim, 1), None);
}

#[test]
fn a_pane_held_down_shows_what_the_person_needs_to_act_on_it() {
    // Its folder gone: the path to name.
    let mut sim = restoring_on_screen();
    sim.reply(|cmd| is_probe(cmd) && for_pane(cmd, 1), probed(ProbeResult::Missing));
    let shown = view(&sim, 1).expect("shown");
    assert_eq!((shown.status, shown.cause, shown.missing_dir), (AgentLifecycle::WorktreeMissing, Cause::MissingDir, Some(Dir::new("/wt/kd-app-1"))));
    // Its plan failed: the attempt a retry names.
    let mut sim = Sim::starting(start_facts());
    sim.facts(on_screen);
    sim.reply(|cmd| is_plan(cmd) && for_pane(cmd, 1), prepared(PlanResult::Failed));
    let shown = view(&sim, 1).expect("shown");
    assert_eq!((shown.status, shown.cause, shown.wake_failed), (AgentLifecycle::FailedToStart, Cause::PlanFailed, None));
    // Not offered while its slot is held: the retry would be refused.
    sim.pane_facts(1, |pane| pane.slot = Slot::Exited { open: CommandId { op: OpId(93), index: 0 }, session: None });
    assert_eq!(view(&sim, 1).map(|view| view.cause), Some(Cause::Exited));
    let held = sim.intent(retry_of(&sim, 1, shown.run.expect("its attempt")));
    assert_eq!(sim.refusal(held), Some(Refusal::Busy));
    sim.pane_facts(1, |pane| pane.slot = Slot::Empty);
    assert_eq!(view(&sim, 1).map(|view| view.cause), Some(Cause::PlanFailed));
    let retry = sim.intent(retry_of(&sim, 1, shown.run.expect("its attempt")));
    assert!(matches!(sim.answer(retry), Some(Answer::Accepted { .. })), "{:?}", sim.answer(retry));
    // A plan nothing here makes again: the person chooses anew — no retry.
    let (mut sim, launch, session) = resumed_and_running(WakeOrigin::Manual);
    ended(&mut sim, &launch, session);
    assert_eq!(exit(&mut sim, &launch, Some(1), 0, 0), ExitAction::Handled);
    sim.reply(lets_go, Outcome::Rejected { why: why("not its launch") });
    let shown = view(&sim, 1).expect("shown");
    assert_eq!((shown.status, shown.cause), (AgentLifecycle::Exited, Cause::Choose), "over its last exit");
    sim.pane_facts(1, |pane| pane.slot = Slot::Empty);
    let shown = view(&sim, 1).expect("shown");
    assert_eq!((shown.status, shown.cause), (AgentLifecycle::FailedToStart, Cause::Choose));
    let retry = sim.intent(retry_of(&sim, 1, shown.run.expect("its attempt")));
    assert_eq!(sim.refusal(retry), Some(Refusal::NotFound));
    // Its conversation may be in use elsewhere: what the registry said.
    let (mut sim, launch, session) = resumed_and_running(WakeOrigin::Restore);
    ended(&mut sim, &launch, session);
    assert_eq!(exit(&mut sim, &launch, Some(0), 0, 0), ExitAction::Handled);
    sim.reply(is_registry, registry(RegistryResult::Unknown));
    let shown = view(&sim, 1).expect("shown");
    assert_eq!((shown.status, shown.cause, shown.occupied), (AgentLifecycle::Exited, Cause::Occupied, Some(RegistryResult::Unknown)));
    // Let in: the permit its open carries, until the page has it.
    let (sim, _, permit) = leased_on_screen();
    assert_eq!(view(&sim, 1).and_then(|view| view.permit), Some(permit));
    let (sim, _, permit, _) = opening_on_screen();
    assert_eq!(view(&sim, 1).and_then(|view| view.permit), Some(permit));
    let (sim, _, _) = fresh_and_running();
    let shown = view(&sim, 1).expect("shown");
    assert_eq!((shown.status, shown.permit), (AgentLifecycle::Running, None));
}

#[test]
fn the_controls_shown_for_a_pane_match_what_its_machine_accepts() {
    let restart = || Intent::Restart { project: test_project_id(), target: stale_restart(), pane: PaneId(1), mode: RestartMode::Fresh };
    for case in ["running", "unconfirmed", "exited", "restarting", "closing", "suspending", "suspended", "sessions down", "remote"] {
        for intent in [restart(), Intent::Suspend { project: test_project_id(), pane: PaneId(1) }, wake(1)] {
            let (mut sim, _, session) = fresh_and_running();
            match case {
                "unconfirmed" => sim.send(Event::SessionUnconfirmed { session }),
                "exited" => sim.send(Event::SessionEnded { session }),
                "restarting" => {
                    sim.intent(sim.restart_request(PaneId(1), RestartMode::Fresh));
                }
                "closing" => {
                    sim.close(close_agent(1));
                }
                "suspending" => sim = suspending_one(),
                "suspended" => sim = suspended_one(),
                "sessions down" => sim.send(Event::SessionsGone),
                "remote" => sim.pane_facts(1, |pane| pane.remote = true),
                _ => {}
            }
            let actions = view(&sim, 1).expect("shown").actions;
            let offered = match intent {
                Intent::Restart { .. } => actions.restart.is_some(),
                Intent::Suspend { .. } => actions.suspend_block.is_none(),
                Intent::Wake { .. } => actions.can_wake,
                _ => unreachable!(),
            };
            let intent = if matches!(intent, Intent::Restart { .. }) { sim.restart_request(PaneId(1), RestartMode::Fresh) } else { intent };
            let ask = sim.intent(intent.clone());
            if offered && matches!(intent, Intent::Restart { .. }) {
                sim.apply(|cmd| matches!(cmd, Cmd::Retire { .. }));
            }
            assert_eq!(matches!(sim.answer(ask), Some(Answer::Accepted { .. })), offered, "{case} {intent:?}: {:?}", sim.answer(ask));
        }
    }
}

#[test]
fn a_restart_keeps_its_claim_when_the_session_becomes_uncertain() {
    let (mut sim, _, session) = fresh_and_running();
    let restart = sim.intent(sim.restart_request(PaneId(1), RestartMode::Fresh));
    sim.apply(|cmd| matches!(cmd, Cmd::Retire { .. }));
    let op = sim.accepted_op(restart);
    assert_eq!(status_of(&sim, 1), Some(AgentLifecycle::Restarting));
    sim.send(Event::SessionUnconfirmed { session });
    assert_eq!(status_of(&sim, 1), Some(AgentLifecycle::Unconfirmed));
    assert!(sim.state.ops.contains_key(&op));
    sim.send(Event::SessionEnded { session });
    assert_eq!(status_of(&sim, 1), Some(AgentLifecycle::Restarting));
}

#[test]
fn a_confirmed_exit_stays_known_after_restart_until_the_page_clears_the_old_slot() {
    let (mut sim, _, session) = fresh_and_running();
    let restart = sim.intent(sim.restart_request(PaneId(1), RestartMode::Fresh));
    sim.drive_leaving(&|cmd| !matches!(cmd, Cmd::Retire { .. } | Cmd::Release { .. }));
    let op = sim.accepted_op(restart);
    assert!(!sim.state.ops.contains_key(&op));
    assert!(sim.state.sessions[&session].ended());
    assert_eq!(status_of(&sim, 1), Some(AgentLifecycle::Exited));
    assert!(snapshot(&sim.state).starts.unwrap().running_teams.is_empty());
}

#[test]
fn the_last_live_slot_does_not_outvote_an_exit_or_a_lost_session_watcher() {
    let (mut sim, _, session) = fresh_and_running();
    sim.send(Event::SessionEnded { session: SessionId(session.0 + 1) });
    assert_eq!(status_of(&sim, 1), Some(AgentLifecycle::Running));
    sim.send(Event::SessionEnded { session });
    assert_eq!(shown_as(&sim, 1), Some((AgentLifecycle::Exited, Cause::Exited)));
    assert_eq!(view(&sim, 1).unwrap().actions.suspend_block, Some(start::SuspendBlock::Stopped));

    let (mut sim, _, _) = fresh_and_running();
    sim.send(Event::SessionsGone);
    assert_eq!(status_of(&sim, 1), Some(AgentLifecycle::Unconfirmed));
    assert!(snapshot(&sim.state).starts.unwrap().running_teams.is_empty());
}

#[test]
fn an_exit_survives_late_reports_without_hiding_an_older_id_that_arrives_late() {
    let mut sim = Sim::booted();
    let appeared = |id| Event::SessionAppeared { session: SessionId(id), attempt: None, owner: own(2), dir: None };
    sim.send(appeared(42));
    let before = sim.state.sessions.clone();
    sim.send(Event::SessionEnded { session: SessionId(42) });
    sim.send(appeared(41));
    sim.send(appeared(42));
    assert!(sim.state.sessions[&SessionId(42)].ended());
    assert!(launch::sessions_match(&sim.state, PaneId(2), Some(SessionId(41))));
    sim.send(Event::SessionUnconfirmed { session: SessionId(42) });
    sim.send(Event::SessionEnded { session: SessionId(42) });
    let sessions = &sim.state.sessions;
    assert!(!before[&SessionId(42)].ended());
    assert_eq!(sessions.latest(), Some(SessionId(42)));
    assert!(sessions[&SessionId(42)].ended());
    assert!(sessions.had_exit(PaneId(2)));
    assert!(launch::sessions_match(&sim.state, PaneId(2), Some(SessionId(41))));
    let bytes = serde_json::to_vec(sessions).unwrap();
    let restored: Sessions = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(&restored, sessions);
}

#[test]
fn a_late_exit_releases_only_its_own_claim_even_if_another_is_still_unconfirmed() {
    let mut sim = Sim::booted();
    let owner = LaunchOwner::Pane { pane: PaneId(2) };
    let a = sim.appear(owner.clone(), None, Some("/wt/kd-app-1"));
    let b = sim.appear(owner.clone(), None, Some("/wt/kd-app-1"));
    for session in [a, b] {
        sim.send(Event::SessionUnconfirmed { session });
    }
    sim.send(Event::SessionEnded { session: a });
    sim.send(Event::SessionEnded { session: a });
    assert!(launch::unconfirmed(&sim.state, PaneId(2)) && launch::pane_busy(&sim.state, &owner));
    let ask = sim.intent(sim.restart_request(PaneId(2), RestartMode::Resume));
    assert_eq!(sim.refusal(ask), Some(Refusal::Busy));
    sim.send(Event::SessionEnded { session: b });
    assert!(!launch::unconfirmed(&sim.state, PaneId(2)) && !launch::pane_busy(&sim.state, &owner));
    sim.send(Event::SessionsGone);
    for intent in [
        Intent::Restart { project: test_project_id(), target: stale_restart(), pane: PaneId(2), mode: RestartMode::Resume },
        Intent::Resume { project: test_project_id(), pane: PaneId(2) },
        Intent::Wake { project: test_project_id(), pane: PaneId(2) },
    ] {
        let ask = sim.intent(intent);
        assert_eq!(sim.refusal(ask), Some(Refusal::SessionsDown));
    }
}

#[test]
fn a_lost_process_is_unconfirmed_even_if_the_page_reports_exit_until_the_host_confirms() {
    let (mut sim, launch, session) = fresh_and_running();
    sim.send(Event::SessionUnconfirmed { session });
    assert_eq!(status_of(&sim, 1), Some(AgentLifecycle::Unconfirmed));
    assert!(snapshot(&sim.state).starts.unwrap().running_teams.is_empty());
    assert!(view(&sim, 1).unwrap().actions.suspend_block.is_some());
    assert!(!view(&sim, 1).unwrap().actions.can_wake);
    sim.pane_facts(1, |pane| pane.slot = Slot::Exited { open: launch.open, session: Some(session) });
    assert_eq!(status_of(&sim, 1), Some(AgentLifecycle::Unconfirmed));
    sim.send(Event::SessionEnded { session });
    sim.send(Event::SessionUnconfirmed { session });
    assert_eq!(status_of(&sim, 1), Some(AgentLifecycle::Exited));
    assert!(sim.state.sessions[&session].ended());
}

#[test]
fn an_ended_process_cannot_be_suspended_or_mistaken_for_a_running_one() {
    let (mut sim, launch, session) = fresh_and_running();
    ended(&mut sim, &launch, session);
    assert_eq!(exit(&mut sim, &launch, Some(0), 0, 0), ExitAction::Leave);
    assert_eq!(status_of(&sim, 1), Some(AgentLifecycle::Exited));
    let ask = sim.intent(Intent::Suspend { project: test_project_id(), pane: PaneId(1) });
    assert_eq!(sim.refusal(ask), Some(Refusal::CannotSuspend));
    assert_eq!(view(&sim, 1).unwrap().actions.suspend_block, Some(start::SuspendBlock::Stopped));
    let ask = sim.intent(wake(1));
    let op = sim.accepted_op(ask);
    assert_eq!(status_of(&sim, 1), Some(AgentLifecycle::Starting));
    let again = sim.intent(wake(1));
    assert_eq!(sim.accepted_op(again), op);
    let_go(&mut sim, &launch);
    assert!(matches!(&sim.steps(1)[..], [due] if matches!(due.cmd, Cmd::PreparePlan { mode: PlanMode::Fresh { choice: None }, .. })));
}

#[test]
fn starting_an_exited_agent_reuses_the_conversation_and_waits_for_release() {
    let (mut sim, launch, session) = resumed_and_running(WakeOrigin::Manual);
    let old_run = sim.row(1).unwrap().run;
    sim.pane_facts(1, |fact| fact.slot = Slot::Exited { open: launch.open, session: Some(session) });
    assert!(!view(&sim, 1).unwrap().actions.can_wake, "no exit yet on the host");
    sim.send(Event::SessionEnded { session });
    assert_eq!(exit(&mut sim, &launch, Some(0), 0, 0), ExitAction::Leave);
    assert!(view(&sim, 1).unwrap().actions.can_wake);
    let ask = sim.intent(wake(1));
    let op = sim.accepted_op(ask);
    assert_ne!(sim.row(1).unwrap().run, old_run);
    sim.apply(lets_go);
    sim.apply(lets_go);
    assert!(owed_to_one(&sim).is_empty(), "still waiting for the old slot");
    let duplicate = sim.intent(wake(1));
    assert_eq!(sim.accepted_op(duplicate), op);
    sim.pane_facts(1, |fact| fact.slot = Slot::Empty);
    let mode = PlanMode::Resume { source: conversation(), origin: WakeOrigin::Manual, retry: false };
    assert!(matches!(&sim.steps(1)[..], [due] if matches!(&due.cmd, Cmd::PreparePlan { mode: requested, .. } if *requested == mode)));
}

fn alpha() -> ModelChoice {
    ModelChoice { id: "alpha".into(), effort: Some("high".into()) }
}

/// Pane 1 made with a model, on screen as `change` leaves it, owed a start.
fn made_with_a_model(change: impl FnOnce(&mut StartPane)) -> Sim {
    let mut sim = Sim::starting(start_facts());
    owe_launch(&mut sim, vec![PaneId(1)]);
    sim.facts(|facts| {
        on_screen(facts);
        let pane = facts.panes.get_mut(&PaneId(1)).expect("pane 1");
        pane.choice = Some(alpha());
        change(pane);
    });
    sim
}

/// The way the one plan asked for pane 1 is to be made.
fn plan_asked(sim: &Sim) -> PlanMode {
    match &sim.steps(1)[..] {
        [Due { cmd: Cmd::PreparePlan { mode, .. }, .. }] => mode.clone(),
        steps => panic!("{steps:?}, {:?}", sim.stage(1)),
    }
}

#[test]
fn every_new_conversation_of_a_pane_begins_with_the_model_it_was_made_with() {
    let chosen = PlanMode::Fresh { choice: Some(alpha()) };
    let mut sim = made_with_a_model(|_| {});
    assert_eq!(plan_asked(&sim), chosen, "its first start");
    let run = sim.row(1).expect("its row").run;
    sim.reply(|cmd| is_plan(cmd) && for_pane(cmd, 1), prepared(PlanResult::Failed));
    sim.intent(retry_of(&sim, 1, run));
    assert_eq!(plan_asked(&sim), chosen, "its failed plan made again");
    let plan = sim.steps(1).remove(0).id;
    sim.apply(|cmd| is_plan(cmd) && for_pane(cmd, 1));
    sim.pane_facts(1, |pane| pane.plan = Some(plan));
    for _ in 0..2 {
        sim.apply(|cmd| is_measure(cmd) && for_pane(cmd, 1));
    }
    assert!(matches!(&sim.steps(1)[..], [due] if matches!(&due.cmd, Cmd::OpenPane { mode, .. } if *mode == chosen)), "{:?}", sim.steps(1));
    let Some(Stage::Opening { launch, .. }) = sim.stage(1).cloned() else { panic!("{:?}", sim.stage(1)) };
    sim.apply(|cmd| is_open(cmd) && for_pane(cmd, 1));
    sim.pane_facts(1, |pane| pane.slot = Slot::Failed { open: launch.open });
    sim.intent(wake(1));
    let_go(&mut sim, &launch);
    assert_eq!(plan_asked(&sim), chosen, "started again once its terminal failed to open");

    // The app came back before there was a conversation to come back to.
    let mut sim = made_with_a_model(|pane| pane.idle = restoring());
    sim.reply(|cmd| is_probe(cmd) && for_pane(cmd, 1), probed(ProbeResult::Present));
    assert_eq!(plan_asked(&sim), chosen, "restored with no conversation");

    let (mut sim, _) = restarting_bound(RestartMode::Fresh);
    sim.pane_facts(1, |pane| pane.choice = Some(alpha()));
    sim.apply(|cmd| is_wake(cmd) && for_pane(cmd, 1));
    sim.save();
    sim.pane_facts(1, |pane| pane.conversation = None);
    assert_eq!(plan_asked(&sim), chosen, "started fresh after a conversation");
}

#[test]
fn a_conversation_carried_on_and_a_pane_on_a_server_are_given_no_model() {
    let mut sim = made_with_a_model(|pane| {
        pane.idle = StartIdle::Waking { origin: WakeOrigin::Manual, from: None };
        pane.conversation = Some(conversation());
    });
    sim.reply(|cmd| is_probe(cmd) && for_pane(cmd, 1), probed(ProbeResult::Present));
    assert_eq!(plan_asked(&sim), resumed_by(WakeOrigin::Manual));

    let mut sim = Sim::starting(start_facts());
    sim.state.world.panes.get_mut(&PaneId(1)).expect("pane 1").remote = true;
    sim.facts(|facts| {
        on_screen(facts);
        let pane = facts.panes.get_mut(&PaneId(1)).expect("pane 1");
        pane.remote = true;
        pane.choice = Some(alpha());
    });
    assert_eq!(plan_asked(&sim), PlanMode::Fresh { choice: None });
}

#[test]
fn a_failed_start_after_exit_accepts_a_new_request_and_never_joins_the_failed_build() {
    let (mut sim, launch, session) = resumed_and_running(WakeOrigin::Manual);
    ended(&mut sim, &launch, session);
    let ask = sim.intent(wake(1));
    let first = sim.accepted_op(ask);
    let_go(&mut sim, &launch);
    sim.reply(|cmd| is_plan(cmd) && for_pane(cmd, 1), prepared(PlanResult::Failed));
    assert_eq!(status_of(&sim, 1), Some(AgentLifecycle::FailedToStart));
    let ask = sim.intent(wake(1));
    let again = sim.accepted_op(ask);
    assert_ne!(again, first);
    assert!(matches!(&sim.steps(1)[..], [due] if due.id.op == again && matches!(&due.cmd,
        Cmd::PreparePlan { mode: PlanMode::Resume { source, .. }, .. } if *source == conversation())));
}

#[test]
fn starting_a_finished_agent_never_retargets_its_plan_to_a_new_binding() {
    for bound in [false, true] {
        let (mut sim, launch, session) = if bound { resumed_and_running(WakeOrigin::Manual) } else { fresh_and_running() };
        ended(&mut sim, &launch, session);
        let ask = sim.intent(wake(1));
        sim.accepted_op(ask);
        let_go(&mut sim, &launch);
        let plan = sim.steps(1).remove(0);
        sim.pane_facts(1, |fact| {
            fact.input += 1;
            fact.bound = true;
            fact.conversation = Some(SessionKey { agent: "cli-a".into(), session: "changed".into() });
        });
        assert!(owed_to_one(&sim).is_empty());
        assert!(matches!(sim.stage(1), Some(Stage::Held { cause: Hold::Choose { .. } })));
        unmoved(&mut sim, |sim| sim.send(Event::Answered { id: plan.id, outcome: prepared(PlanResult::Failed) }));
    }
}

#[test]
fn a_wake_is_offered_exactly_when_asking_for_it_would_be_taken() {
    let parked = |sim: &mut Sim, screen: bool| {
        sim.facts(|facts| {
            if screen {
                on_screen(facts);
            }
            facts.panes.get_mut(&PaneId(1)).expect("pane 1").idle = StartIdle::Parked;
        })
    };
    let cases: Vec<(&str, bool)> = vec![
        ("parked", true),
        ("parked off screen", true),
        ("parked, its agent not installed", false),
        ("parked, being closed", false),
        ("suspended", true),
        ("suspended, its agent not installed", false),
        ("its folder gone", true),
        ("running", false),
        ("ready, coming up by itself", false),
    ];
    for (case, offered) in cases {
        let mut sim = match case {
            "running" => fresh_and_running().0,
            "its folder gone" => {
                let mut sim = restoring_on_screen();
                sim.reply(|cmd| is_probe(cmd) && for_pane(cmd, 1), probed(ProbeResult::Missing));
                sim
            }
            _ => Sim::starting(start_facts()),
        };
        match case {
            "parked" => parked(&mut sim, true),
            "parked off screen" => parked(&mut sim, false),
            "parked, its agent not installed" => {
                parked(&mut sim, true);
                sim.pane_facts(1, |pane| pane.available = false);
            }
            "parked, being closed" => {
                parked(&mut sim, true);
                sim.close(close_agent(1));
            }
            "suspended" | "suspended, its agent not installed" => {
                sim = suspended_one();
                sim.pane_facts(1, |pane| {
                    pane.idle = StartIdle::Suspended { at: "2026-12-01T10:00:00Z".into() };
                    pane.available = case == "suspended";
                });
            }
            "ready, coming up by itself" => sim.facts(on_screen),
            _ => {}
        }
        let shown = view(&sim, 1).expect("shown").actions.can_wake;
        assert_eq!(shown, offered, "{case}");
        let ask = sim.intent(wake(1));
        assert_eq!(matches!(sim.answer(ask), Some(Answer::Accepted { .. })), shown, "{case}: {:?}", sim.answer(ask));
        // Refused in its own code, which the page words as it is.
        let refused = match case {
            "parked, its agent not installed" | "suspended, its agent not installed" => Some(Refusal::AgentUnavailable),
            "running" | "ready, coming up by itself" => Some(Refusal::AlreadyUp),
            _ => None,
        };
        if refused.is_some() {
            assert_eq!(sim.refusal(ask), refused, "{case}");
        }
    }
}

fn assignment(terminal: Option<SessionId>) -> model::Assignment {
    model::Assignment { caller: PaneId(2), from: "impl-1".into(), from_role_id: None, role: "reviewer".into(), terminal, activity: terminal.map(|_| model::SeatActivity::Ready) }
}

fn assign(terminal: Option<SessionId>) -> Intent {
    Intent::Reassign {
        project: test_project_id(),
        pane: PaneId(1),
        assignment: assignment(terminal),
    }
}

fn assigning(cmd: &Cmd) -> bool {
    matches!(cmd, Cmd::AssignSeat { .. })
}

#[test]
fn an_assignment_must_stop_only_the_terminal_the_caller_saw_idle() {
    let mut sim = Sim::starting(start_facts());
    let live = sim.appear(LaunchOwner::Pane { pane: PaneId(1) }, None, None);
    for expected in [None, Some(SessionId(live.0 + 1))] {
        let ask = sim.intent(assign(expected));
        assert_eq!(sim.refusal(ask), Some(Refusal::Busy));
        assert!(!sim.state.sessions[&live].ended());
        assert!(sim.pending_matching(assigning).is_empty());
    }
}

#[test]
fn an_assignment_waits_for_stop_and_the_saved_seat_before_starting_fresh() {
    for accepted in [false, true] {
        let (mut sim, launch, live) = resumed_and_running(WakeOrigin::Manual);
        sim.facts(|facts| facts.active = Some(elsewhere()));
        let ask = sim.intent(assign(Some(live)));
        assert_eq!(sim.answer(ask), None);
        assert!(sim.pending_matching(assigning).is_empty());
        sim.drive_leaving(&assigning);
        assert_eq!(sim.pending_matching(assigning).len(), 1);
        assert_eq!(sim.answer(ask), None);
        assert!(sim.pending_matching(|cmd| is_plan(cmd) && for_pane(cmd, 1)).is_empty());
        // The page reports the stopped process's end, and nothing later yet.
        ended(&mut sim, &launch, live);
        if accepted {
            sim.apply(assigning);
            assert_eq!(sim.answer(ask), None);
            sim.save();
            let by = sim.accepted_op(ask);
            assert_eq!(sim.row(1).and_then(|row| row.debt), Some(Debt::Restart { pinned: false, by, mode: RestartMode::Fresh }));
        } else {
            sim.reply(assigning, Outcome::Rejected { why: why("role") });
            assert_eq!(sim.refusal(ask), Some(Refusal::Rejected { why: why("role") }));
            assert!(matches!(sim.row(1).and_then(|row| row.debt), Some(Debt::Restart { mode: RestartMode::Resume, .. })));
        }
        assert_eq!(status_of(&sim, 1), Some(AgentLifecycle::Starting), "accepted: {accepted}");
    }
}

#[test]
fn changing_an_assignment_while_down_does_not_request_a_start() {
    let mut sim = Sim::starting(start_facts());
    sim.pane_facts(1, |pane| pane.idle = StartIdle::Parked);
    let ask = sim.intent(assign(None));
    sim.drive();
    sim.accepted_op(ask);
    assert!(sim.row(1).and_then(|row| row.debt).is_none());
    assert!(sim.steps(1).is_empty());
}

#[test]
fn an_assignment_after_a_normal_exit_leaves_the_pane_down() {
    let (mut sim, launch, session) = fresh_and_running();
    ended(&mut sim, &launch, session);
    assert_eq!(exit(&mut sim, &launch, Some(0), 0, 0), ExitAction::Leave);
    assert!(matches!(sim.stage(1), Some(Stage::Started { .. })));
    let ask = sim.intent(assign(None));
    sim.drive_leaving(&assigning);
    assert!(released(&sim).is_empty());
    sim.apply(assigning);
    sim.save();
    sim.accepted_op(ask);
    assert!(sim.steps(1).is_empty());
    assert_eq!(sim.cause(1), Cause::Exited);
}

#[test]
fn an_assignment_preserves_an_exited_or_failed_slot_on_screen_even_on_refusal() {
    let open = CommandId { op: OpId(91), index: 0 };
    for slot in [Slot::Exited { open, session: None }, Slot::Failed { open }] {
        for accepted in [false, true] {
            let mut sim = Sim::starting(start_facts());
            sim.facts(|facts| {
                facts.active = Some(test_project_id());
                facts.panes.get_mut(&PaneId(1)).unwrap().slot = slot.clone();
            });
            let ask = sim.intent(assign(None));
            sim.drive_leaving(&assigning);
            assert!(released(&sim).is_empty());
            if accepted {
                sim.apply(assigning);
                sim.save();
                sim.accepted_op(ask);
            } else {
                sim.reply(assigning, Outcome::Rejected { why: why("role") });
                assert_eq!(sim.refusal(ask), Some(Refusal::Rejected { why: why("role") }));
            }
            assert!(sim.steps(1).is_empty());
            assert!(matches!(sim.cause(1), Cause::Exited | Cause::Failed));
        }
    }
}

#[test]
fn an_assignment_cannot_withdraw_a_start_owed_to_a_new_member() {
    let mut sim = Sim::starting(start_facts());
    start::seated(&mut sim.state, OpId(77), vec![PaneId(1)], None);
    let ask = sim.intent(assign(None));
    assert_eq!(sim.refusal(ask), Some(Refusal::Busy));
    assert_eq!(sim.row(1).and_then(|row| row.debt), Some(Debt::Seated));
}

#[test]
fn archive_parks_remote_clients_added_singly_or_with_a_team_before_and_after_reload() {
    let mut live = Sim::starting(root_facts());
    live.intent(seat("1"));
    live.revision = 1;
    live.reply(|cmd| matches!(cmd, Cmd::AddPane { .. }), Outcome::Seated { revision: Some(Revision(1)), panes: vec![PaneId(4)], remote: vec![PaneId(4)] });
    live.drive();

    live.intent(Intent::CreateTeam { project: test_project_id(), team: team("n"), site: live.checked_main("root", true), draft: draft(), members: vec![draft(), draft()] });
    let due = live.pending_matching(|cmd| matches!(cmd, Cmd::AddTeam { .. })).pop().unwrap();
    live.begin_team(due.id);
    live.revision = 2;
    live.reply(|cmd| matches!(cmd, Cmd::AddTeam { .. }), Outcome::Seated { revision: Some(Revision(2)), panes: vec![PaneId(5), PaneId(6)], remote: vec![PaneId(6)] });
    live.drive();

    let mut saved = deck();
    let project = &mut saved.projects[0];
    project.teams.push(TeamFacts { common: None, id: team("n"), at: TeamAtFacts::Attached { cwd: Dir::new("/repo"), branch: None } });
    project.panes.extend([PaneFacts { remote: true, ..pane_facts(4, "1") }, pane_facts(5, "n"), PaneFacts { remote: true, ..pane_facts(6, "n") }]);

    let locals = vec![PaneId(1), PaneId(2), PaneId(3), PaneId(5)];
    for mut sim in [live, Sim::booted_with(saved, vec![])] {
        let archive = Intent::Archive { project: test_project_id() };
        assert_eq!(super::queries::preview(&sim.state, &archive).stops, locals);
        sim.intent(archive);
        sim.drive();
        let clients = vec![PaneId(4), PaneId(6)];
        assert!(sim.carried.contains(&Cmd::MarkArchived { project: test_project_id(), panes: locals.clone(), park: clients.clone() }));

        sim.intent(Intent::Restore { project: test_project_id() });
        sim.drive();
        let again = Intent::Archive { project: test_project_id() };
        assert!(super::queries::preview(&sim.state, &again).stops.is_empty());
        sim.intent(again);
        sim.drive();
        assert!(sim.carried.contains(&Cmd::MarkArchived { project: test_project_id(), panes: vec![], park: clients }));
    }
}

fn root_facts() -> StartFacts {
    let mut facts = start_facts();
    let mut project = start::StartProject {
        archived: None,
        instance: "ws-a#1".into(),
        folders: starts_at("root", "/repo"),
        assigned_at: Revision(0),
        teams: BTreeMap::new(),
    };
    project.teams.insert(team("1"), start::StartDirectory { cwd: "/wt/kd-app-1".into(), assigned_at: Revision(0), source: None });
    facts.projects.insert(test_project_id(), project);
    facts.projects.insert(elsewhere(), start::StartProject {
        archived: None,
        instance: "ws-b#1".into(),
        folders: starts_at("root", "/b"),
        assigned_at: Revision(0),
        teams: BTreeMap::new(),
    });
    facts
}

#[test]
fn plugin_roots_include_a_confirmed_archive_without_panes_or_any_active_project() {
    for alone in [false, true] {
        let mut deck = start_deck();
        let mut facts = root_facts();
        let row = deck.projects.last_mut().unwrap();
        row.archived = true;
        row.folders = vec![plain("first", "/b", None), plain("second", "/extra", None)];
        let root = facts.projects.get_mut(&elsewhere()).unwrap();
        root.archived = Some(true);
        root.folders = starts_at("first", "/b");
        facts.active = None;
        if alone {
            deck.projects.remove(0);
            facts.projects.remove(&test_project_id());
            facts.panes.clear();
        } else {
            facts.active = Some(test_project_id());
        }
        let mut sim = Sim::new(Vec::new());
        let ask = sim.next_ask();
        sim.send(Event::Handshake { ask, deck, load: Load::Loaded, starts: Some(facts) });
        sim.drive();
        let archived = &sim.state.plugin_roots().0[&elsewhere()];
        assert_eq!(archived.folders.iter().map(|(id, at)| (id.as_str(), at.cwd.as_str())).collect::<Vec<_>>(), [("first", "/b")]);
        assert_eq!(archived.instance, "ws-b#1");
        assert!(!sim.state.live_roots().0.contains_key(&elsewhere()));
        assert_eq!(sim.state.live_roots().0.contains_key(&test_project_id()), !alone);
        sim.facts(|facts| facts.projects.get_mut(&elsewhere()).unwrap().folders.clear());
        assert!(sim.state.plugin_roots().0[&elsewhere()].folders.is_empty());
        sim.facts(|facts| { facts.projects.remove(&elsewhere()); });
        assert!(!sim.state.plugin_roots().0.contains_key(&elsewhere()));
    }
}

#[test]
fn plugin_roots_survive_archive_and_restore_but_end_on_close() {
    let mut sim = Sim::starting(root_facts());
    let plugin = sim.state.plugin_roots().0[&elsewhere()].clone();
    let generation = sim.state.live_roots().0[&elsewhere()].folders["root"].generation;
    let visibility = |archived| move |facts: &mut StartFacts| {
        let root = facts.projects.get_mut(&elsewhere()).unwrap();
        root.archived = archived;
        root.assigned_at = facts.deck_rev;
    };
    sim.intent(Intent::Archive { project: elsewhere() });
    sim.drive();
    assert!(sim.state.world.projects[&elsewhere()].archived);
    sim.facts(visibility(Some(true)));
    assert!(!sim.state.live_roots().0.contains_key(&elsewhere()));
    assert_eq!(sim.state.plugin_roots().0[&elsewhere()], plugin);
    sim.intent(Intent::Restore { project: elsewhere() });
    sim.drive();
    assert!(!sim.state.world.projects[&elsewhere()].archived);
    assert!(!sim.state.live_roots().0.contains_key(&elsewhere()));
    sim.facts(visibility(None));
    assert_eq!(sim.state.live_roots().0[&elsewhere()].folders["root"].cwd, "/b");
    assert_eq!(sim.state.plugin_roots().0[&elsewhere()], plugin);
    let ask = sim.next_ask();
    sim.send(Event::BeginRootWrite { ask, project: elsewhere(), team: None, folder_id: Some("root".into()), generation, registration: None, claim: Default::default() });
    assert_eq!(sim.refusal(ask), Some(Refusal::TargetLeaving));
    sim.close(Intent::CloseProject { project: elsewhere(), consent: Consent::default() });
    assert!(!sim.state.plugin_roots().0.contains_key(&elsewhere()));
    sim.drive();
    assert!(!sim.state.plugin_roots().0.contains_key(&elsewhere()));
}

#[test]
fn project_creation_checks_the_last_folder_before_adding_any_of_them() {
    use crate::domain::doors::InspectionError;
    let mut sim = Sim::booted();
    let id = ProjectId("new".into());
    let make = |name: &str, paths: &[&str]| Intent::CreateProject {
        project: id.clone(), name: name.into(), worktree_base: None,
        folders: paths.iter().map(|p| p.to_string()).collect(),
    };
    let blank = sim.intent(make("project", &["/ok", " "]));
    assert_eq!(sim.refusal(blank), Some(Refusal::BlankCwd));
    let unnamed = sim.intent(make("  ", &["/ok"]));
    assert_eq!(sim.refusal(unnamed), Some(Refusal::ProjectNameRequired));
    let create = || make("project", &["/ok", "/other"]);
    let failed = sim.intent(create());
    sim.inspect(|result| *result = Err(InspectionError::Unavailable(Dir::new("/other"))));
    assert_eq!(sim.refusal(failed), Some(Refusal::FolderUnavailable { path: "/other".into() }));
    let duplicate = sim.intent(create());
    sim.inspect(|result| result.as_mut().unwrap().selected[1].key = (1, 0));
    assert_eq!(sim.refusal(duplicate), Some(Refusal::DuplicateFolder { path: "/other".into() }));
    let lost = sim.intent(create());
    sim.inspect(|result| result.as_mut().unwrap().linked.push(Dir::new("/other")));
    assert_eq!(sim.refusal(lost), Some(Refusal::LinkedFolder { path: "/other".into() }));
    assert!(!sim.state.world.projects.contains_key(&id));
    assert!(sim.pending().is_empty());

    let missing_git = sim.intent(make("project", &["/ok", "/wt/kd-app-1"]));
    sim.inspect(|_| {});
    assert_eq!(sim.refusal(missing_git), Some(Refusal::FolderUnavailable { path: "/wt/kd-app-1".into() }));

    let ask = sim.intent(create());
    sim.inspect(|_| {});
    let pending = sim.pending();
    let [Due { cmd: Cmd::AddProject { draft, .. }, .. }] = pending.as_slice() else { panic!("one deck write") };
    let project = &sim.state.world.projects[&id];
    assert_eq!(project.folders.iter().map(|folder| folder.path.as_str()).collect::<Vec<_>>(), ["/ok", "/other"]);
    assert_eq!(draft.folders, project.folders);
    sim.reply(|_| true, Outcome::Rejected { why: why("failed") });
    assert!(matches!(sim.refusal(ask), Some(Refusal::Rejected { .. })));
    assert!(!sim.state.world.projects.contains_key(&id));

    let ask = sim.intent(make("project", &[]));
    assert!(!sim.owed().iter().any(|effect| matches!(effect, Effect::InspectProject { .. })));
    let pending = sim.pending();
    let [Due { cmd: Cmd::AddProject { draft, .. }, .. }] = pending.as_slice() else { panic!("one deck write") };
    assert!(draft.folders.is_empty());
    sim.apply(|cmd| matches!(cmd, Cmd::AddProject { .. }));
    assert_eq!(sim.answer(ask), None);
    sim.save();
    assert!(matches!(sim.answer(ask), Some(Answer::Accepted { minted, .. }) if minted.project == Some(id)));
}

fn add_folder(path: &str) -> Intent {
    Intent::AddFolder { project: test_project_id(), page: 0, instance: "ws-a#1".into(), path: path.into() }
}

#[test]
fn adding_a_folder_keeps_the_project_and_rolls_back_only_the_new_claim() {
    let mut sim = Sim::starting(root_facts());
    let original = sim.state.world.clone();
    let roots = sim.state.live_roots().clone();
    let plugins = sim.state.plugin_roots().clone();
    let duplicate = sim.intent(add_folder("/repo/"));
    sim.inspect(|_| {});
    assert_eq!(sim.refusal(duplicate), Some(Refusal::DuplicateFolder { path: "/repo".into() }));
    let alias = sim.intent(add_folder("/link"));
    sim.inspect(|result| {
        let facts = result.as_mut().unwrap();
        facts.known_keys.insert(Dir::new("/repo"), facts.selected[0].key);
    });
    assert_eq!(sim.refusal(alias), Some(Refusal::DuplicateFolder { path: "/link".into() }));
    let moved = sim.next_ask();
    sim.send(Event::Assigning { ask: moved, intent: add_folder("/link"), candidates: vec![], numbers: vec![], resolved: Some(Dir::new("/first")) });
    sim.inspect(|result| result.as_mut().unwrap().selected[0].resolved = Dir::new("/elsewhere"));
    assert_eq!(sim.refusal(moved), Some(Refusal::FolderUnavailable { path: "/link".into() }));
    let stale = sim.intent(add_folder("/notes"));
    sim.facts(|facts| facts.projects.get_mut(&test_project_id()).unwrap().instance = "new".into());
    sim.inspect(|_| {});
    assert_eq!(sim.refusal(stale), Some(Refusal::ProjectChanged));
    sim.facts(|facts| facts.projects.get_mut(&test_project_id()).unwrap().instance = "ws-a#1".into());
    assert_eq!(sim.state.world, original);
    assert!(sim.pending().is_empty());

    let ask = sim.intent(add_folder("/notes"));
    sim.inspect(|_| {});
    assert!(managed::protected(&sim.state, None).contains(&Dir::new("/notes")));
    let parallel = sim.intent(add_folder("/other"));
    assert_eq!(sim.refusal(parallel), Some(Refusal::Busy));
    sim.reply(|cmd| matches!(cmd, Cmd::AddFolder { .. }), Outcome::Rejected { why: why("failed") });
    assert!(matches!(sim.refusal(ask), Some(Refusal::Rejected { .. })));
    assert_eq!(sim.state.world, original);
    assert!(!managed::protected(&sim.state, None).contains(&Dir::new("/notes")));
    assert_eq!(sim.state.live_roots().0[&test_project_id()].folders["root"].cwd, roots.0[&test_project_id()].folders["root"].cwd);
    assert_eq!(sim.state.plugin_roots().0[&test_project_id()].folders["root"].cwd, plugins.0[&test_project_id()].folders["root"].cwd);
}

#[test]
fn a_new_folder_is_protected_until_saved_without_granting_new_plugin_or_native_roots() {
    let mut sim = Sim::starting(root_facts());
    let roots = sim.state.live_roots().clone();
    let plugins = sim.state.plugin_roots().clone();
    let before = sim.state.world.clone();
    let board = super::queries::board_facts(&sim.state, &test_project_id());
    let ask = sim.intent(add_folder("/notes"));
    sim.inspect(|_| {});
    sim.apply(|cmd| matches!(cmd, Cmd::AddFolder { .. }));
    let archive = sim.intent(Intent::Archive { project: test_project_id() });
    assert_eq!(sim.refusal(archive), Some(Refusal::Busy));
    assert_eq!(sim.answer(ask), None);
    assert_eq!(sim.state.live_roots(), &roots);
    assert_eq!(sim.state.plugin_roots(), &plugins);
    sim.save();
    sim.accepted_op(ask);
    assert_eq!(super::queries::board_facts(&sim.state, &test_project_id()), board);
    assert_eq!(sim.state.live_roots(), &roots);
    assert_eq!(sim.state.plugin_roots(), &plugins);

    let second = sim.intent(add_folder("/second"));
    sim.inspect(|result| {
        let row = &mut result.as_mut().unwrap().selected[0];
        row.id = "second".into();
        row.git = Some(crate::domain::world::GitIdentity {
            root: Dir::new("/second"), common: Dir::new("/second/.git"), identity: Some("git".into()),
        });
    });
    let due = sim.pending().pop().unwrap();
    let Cmd::AddFolder { expected, folder, .. } = &due.cmd else { panic!("append") };
    assert_eq!(expected.iter().map(|f| f.id.as_str()).collect::<Vec<_>>(), ["root", "folder-0"]);
    sim.apply(|_| true);
    let next = sim.next_ask();
    sim.send(Event::ActivatePage { ask: next, page: 1 });
    let replay = sim.pending().pop().unwrap();
    assert!(matches!(&replay.cmd, Cmd::AddFolder { instance: None, folder: f, expected: e, .. } if f == folder && e == expected));
    sim.save();
    assert_eq!(sim.answer(second), None);
    let revision = Revision(sim.revision + 1);
    sim.send(Event::Page { page: 1, event: PageEvent::Answered {
        id: replay.id, outcome: Outcome::Unchanged { revision: Some(revision) },
    } });
    assert_eq!(sim.answer(second), None);
    sim.send(Event::Page { page: 1, event: PageEvent::DeckSaved { revision } });
    sim.accepted_op(second);
    let project_record = &sim.state.world.projects[&test_project_id()];
    assert_eq!(project_record.folders.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), ["/repo", "/notes", "/second"]);
    assert_eq!(project_record.folders[2].common, Some(Dir::new("/second/.git")));
    assert_eq!(sim.state.world.teams, before.teams);
    assert_eq!(sim.state.world.panes, before.panes);
}

#[test]
fn changing_a_folder_requires_the_same_users_and_candidate_under_the_commands_own_hold() {
    use crate::domain::doors::{Observations, Selected};
    use queries::{FolderChange, FolderChangeAction, FolderUsageDisk, FolderUsageRead};

    let mut sim = Sim::starting(root_facts());
    let original = sim.state.world.clone();
    let from = original.projects[&elsewhere()].folders[0].clone();
    let observed = |path: &str, inode, id: &str| Observations {
        selected: vec![Selected {
            path: Dir::new(path), resolved: Dir::new(path), key: (1, inode),
            id: id.into(), identity: None, git: None, linked: false,
        }],
        bases: vec![Dir::new("/wt")], ..Default::default()
    };
    let disk = FolderUsageDisk {
        inspection: Some(observed("/b", 1, "old")), resolved: BTreeMap::new(), journal_confirmed: true,
        missing: BTreeMap::new(),
    };
    let mut read = FolderUsageRead {
        page: 0, seq: sim.state.starts.facts.as_ref().unwrap().seq, project: elsewhere(),
        instance: "ws-b#1".into(), folder_id: from.id.clone(), journal_lines: Some(0),
        history: migration::SessionHistory { records: BTreeMap::new(), garbage: 0, foreign: 0, ambiguous: vec![] },
        supports_resume: BTreeMap::new(),
    };
    let preview = |sim: &Sim, read: &FolderUsageRead| {
        let check = read.change_check(&sim.state, from.clone(), "/next".into()).unwrap();
        let FolderChange::Plan { plan } = check.answer(&sim.state, &disk, Ok(observed("/next", 2, "page")), &BTreeMap::new()).unwrap()
            else { panic!("plan") };
        plan
    };
    let confirm = |sim: &mut Sim, plan, read: &FolderUsageRead, inode| {
        let ask = sim.next_ask();
        sim.send(Event::Assigning {
            ask, intent: Intent::ChangeFolder { plan }, candidates: vec![format!("host-{}", ask.0)],
            numbers: vec![], resolved: Some(Dir::new("/next")),
        });
        let id = sim.pending().pop().unwrap().id;
        let wrong = sim.next_ask();
        sim.send(Event::BeginDetach {
            ask: wrong, id, read: Box::new(read.clone()), usage: queries::FolderUsage::Free,
        });
        assert_eq!(sim.refusal(wrong), Some(Refusal::ProjectChanged));
        let grant = sim.next_ask();
        sim.send(Event::BeginChange {
            ask: grant, id, read: Box::new(read.clone()),
            disk: Box::new(queries::FolderChangeDisk {
                usage: disk.clone(), candidate: Ok(observed("/next", inode, "second-inspection")),
                worktree_links: BTreeMap::new(),
            }),
        });
        ask
    };
    let replace = preview(&sim, &read);
    assert_eq!(replace.action, FolderChangeAction::Replace);
    let swapped = confirm(&mut sim, replace.clone(), &read, 3);
    assert_eq!(sim.refusal(swapped), Some(Refusal::ProjectChanged));

    // The closed session changes the action, even with the same page and sequence.
    read.history.records.insert(elsewhere(), vec![migration::RecordedStart {
        agent: "cli".into(), session_id: "s".into(), cwd: "/b".into(), branch: None, team_id: None, bound_at: None,
    }]);
    let busy = confirm(&mut sim, replace.clone(), &read, 2);
    assert_eq!(sim.refusal(busy), Some(Refusal::ProjectChanged));
    let add = preview(&sim, &read);
    assert_eq!(add.action, FolderChangeAction::Add);
    read.history.records.get_mut(&elsewhere()).unwrap()[0].session_id = "another".into();
    let changed = confirm(&mut sim, add, &read, 2);
    assert_eq!(sim.refusal(changed), Some(Refusal::ProjectChanged));
    assert_eq!(sim.state.world, original);

    read.history.records.clear();
    let ask = confirm(&mut sim, replace, &read, 2);
    let due = sim.pending().pop().unwrap();
    let Cmd::ChangeFolder { target, .. } = &due.cmd else { panic!("one write") };
    assert_eq!(target.len(), 1);
    assert_eq!(target[0].id, format!("host-{}", ask.0));
    sim.apply(|_| true);
    assert!(managed::protected(&sim.state, None).contains(&Dir::new("/next")));
    assert!(sim.state.live_roots().0[&elsewhere()].folders.is_empty());
    assert_eq!(sim.answer(ask), None);

    let next = sim.next_ask();
    sim.send(Event::ActivatePage { ask: next, page: 1 });
    let revision = Revision(sim.revision + 1);
    sim.send(Event::Page { page: 0, event: PageEvent::Answered {
        id: due.id, outcome: Outcome::Rejected { why: why("failed") },
    } });
    sim.send(Event::Page { page: 1, event: PageEvent::Answered {
        id: due.id, outcome: Outcome::Unchanged { revision: Some(revision) },
    } });
    assert_eq!(sim.answer(ask), None);
    sim.send(Event::Page { page: 1, event: PageEvent::DeckSaved { revision } });
    sim.accepted_op(ask);
    assert_eq!(&sim.state.world.projects[&elsewhere()].folders, target);
}

#[test]
fn detaching_a_folder_holds_its_bindings_until_refusal_or_a_saved_receipt() {
    let mut sim = Sim::starting(root_facts());
    let original = sim.state.world.clone();
    let roots = sim.state.plugin_roots().clone();
    let detach = |folder: &str| Intent::DetachFolder {
        project: test_project_id(), page: 0, instance: "ws-a#1".into(), folder_id: folder.into(),
    };
    sim.intent(add_folder("/notes"));
    sim.inspect(|_| {});
    sim.apply(|cmd| matches!(cmd, Cmd::AddFolder { .. }));
    sim.save();
    let missing = sim.intent(detach("missing"));
    assert_eq!(sim.refusal(missing), Some(Refusal::ProjectChanged));

    let outside = sim.intent(Intent::CreateTeam {
        project: test_project_id(), team: team("pending"), site: Site::Existing { cwd: Dir::new("/notes/deep") }, draft: draft(), members: vec![],
    });
    assert_eq!(sim.refusal(outside), Some(Refusal::ProjectChanged));
    // The deck may have already written this team. It is not in World
    // until the reply arrives, so a usage query alone can still say Free.
    sim.intent(Intent::CreateTeam {
        project: test_project_id(), team: team("pending"), site: sim.checked_main("folder-0", false),
        draft: draft(), members: vec![],
    });
    sim.write_journals();
    let racing = sim.intent(detach("folder-0"));
    assert_eq!(sim.refusal(racing), Some(Refusal::Busy));
    sim.reply(|cmd| matches!(cmd, Cmd::AddTeam { .. }), Outcome::Rejected { why: why("failed") });
    sim.drive();

    let refused = sim.intent(detach("folder-0"));
    let moving = standalone(&mut sim, "/old", "/new", "topic");
    assert_eq!(sim.refusal(moving), Some(Refusal::Busy));
    sim.reply(|cmd| matches!(cmd, Cmd::DetachFolder { .. }), Outcome::Rejected { why: why("failed") });
    assert!(matches!(sim.refusal(refused), Some(Refusal::Rejected { .. })));
    assert!(managed::protected(&sim.state, None).contains(&Dir::new("/notes")));

    let detach = sim.intent(detach("folder-0"));
    let due = sim.pending().pop().unwrap();
    sim.apply(|cmd| matches!(cmd, Cmd::DetachFolder { .. }));
    sim.save();
    assert_eq!(sim.answer(detach), None);
    let ask = sim.next_ask();
    let read = queries::FolderUsageRead {
        page: 0, seq: sim.state.starts.facts.as_ref().unwrap().seq, project: test_project_id(),
        instance: "ws-a#1".into(), folder_id: "folder-0".into(),
        history: migration::SessionHistory { records: BTreeMap::new(), garbage: 0, foreign: 0, ambiguous: vec![] },
        journal_lines: Some(0), supports_resume: BTreeMap::new(),
    };
    sim.send(Event::BeginDetach { ask, id: due.id, read: Box::new(read), usage: queries::FolderUsage::Free });
    assert_eq!(sim.accepted_op(ask), due.id.op);
    sim.apply(|cmd| matches!(cmd, Cmd::DetachFolder { .. }));
    let create = |project, path| Intent::CreateTeam {
        project, team: team("new"), site: Site::Existing { cwd: Dir::new(path) }, draft: draft(), members: vec![],
    };
    let here = sim.intent(create(test_project_id(), "/repo"));
    assert_eq!(sim.refusal(here), Some(Refusal::Busy));
    let there = sim.intent(create(elsewhere(), "/b"));
    sim.write_journals();
    sim.apply(|cmd| matches!(cmd, Cmd::AddTeam { .. }));
    assert_eq!(sim.answer(there), None);
    assert_eq!(sim.state.plugin_roots().0[&test_project_id()], roots.0[&test_project_id()]);
    assert!(managed::protected(&sim.state, None).contains(&Dir::new("/notes")));
    assert_eq!(sim.answer(detach), None);

    let next = sim.next_ask();
    sim.send(Event::ActivatePage { ask: next, page: 1 });
    let replay = sim.pending_matching(|cmd| matches!(cmd, Cmd::DetachFolder { instance: None, .. })).pop().unwrap();
    assert_eq!(replay.id, due.id);
    let revision = Revision(sim.revision + 1);
    sim.send(Event::Page { page: 1, event: PageEvent::Answered {
        id: replay.id, outcome: Outcome::Applied { revision: Some(revision) },
    } });
    let team = sim.pending_matching(|cmd| matches!(cmd, Cmd::AddTeam { place: crate::domain::command::TeamPlace::Checking { replay: Some(_), .. }, .. })).pop().unwrap();
    sim.send(Event::Page { page: 1, event: PageEvent::Answered {
        id: team.id, outcome: Outcome::Unchanged { revision: Some(revision) },
    } });
    sim.send(Event::Page { page: 1, event: PageEvent::DeckSaved { revision } });
    sim.accepted_op(there);
    assert_eq!(sim.answer(detach), None);
    sim.send(Event::Page { page: 1, event: PageEvent::Answered {
        id: replay.id, outcome: Outcome::Unchanged { revision: Some(revision) },
    } });
    sim.accepted_op(detach);
    assert_eq!(sim.state.world.projects[&test_project_id()], original.projects[&test_project_id()]);
    assert!(!managed::protected(&sim.state, None).contains(&Dir::new("/notes")));
}

#[test]
fn detaching_a_folder_excludes_its_writers_and_leaves_the_others_their_access() {
    let mut sim = Sim::starting(root_facts());
    let detach = || Intent::DetachFolder {
        project: elsewhere(), page: 0, instance: "ws-b#1".into(), folder_id: "root".into(),
    };
    let write = |sim: &mut Sim, generation| {
        let ask = sim.next_ask();
        sim.send(Event::BeginRootWrite { ask, project: elsewhere(), team: None, folder_id: Some("root".into()), generation, registration: None, claim: Default::default() });
        sim.answer(ask).unwrap()
    };
    let old = sim.state.live_roots().0[&elsewhere()].folders["root"].generation;
    let plugin = sim.state.plugin_roots().0[&elsewhere()].folders["root"].generation;
    sim.intent(Intent::AddFolder { project: elsewhere(), page: 0, instance: "ws-b#1".into(), path: "/next".into() });
    sim.inspect(|result| {
        let row = &mut result.as_mut().unwrap().selected[0];
        row.identity = Some("checkout".into());
        row.git = Some(crate::domain::world::GitIdentity {
            root: row.path.clone(), common: Dir::new("/next/.git"), identity: Some("common".into()),
        });
    });
    sim.apply(|cmd| matches!(cmd, Cmd::AddFolder { .. }));
    assert!(sim.state.live_roots().0[&elsewhere()].git_folders.is_empty());
    sim.save();
    sim.facts(|facts| {
        facts.projects.get_mut(&elsewhere()).unwrap().folders.extend(starts_at("folder-0", "/next"));
    });
    let other = sim.state.plugin_roots().0[&elsewhere()].folders["folder-0"].clone();
    let generation = sim.state.live_roots().0[&elsewhere()].git_folders["folder-0"].directory.generation;
    assert_eq!(write(&mut sim, generation), Answer::refused(Refusal::TargetLeaving));
    let selected = |sim: &mut Sim| {
        let ask = sim.next_ask();
        sim.send(Event::BeginRootWrite {
            ask, project: elsewhere(), team: None, folder_id: Some("folder-0".into()), generation,
            registration: None, claim: Default::default(),
        });
        sim.answer(ask).unwrap()
    };
    let Answer::Leased { permit } = selected(&mut sim) else { panic!("saved second folder") };
    assert_eq!(sim.state.writers[&permit].dir, Some(Dir::new("/next")));
    assert_eq!(sim.state.writers[&permit].space, Some(Dir::new("/next/.git")));
    let busy = sim.intent(Intent::DetachFolder {
        project: elsewhere(), page: 0, instance: "ws-b#1".into(), folder_id: "folder-0".into(),
    });
    assert_eq!(sim.refusal(busy), Some(Refusal::Busy));
    sim.send(Event::WriteEnded { permit });
    // A linked checkout is held itself, with the folder it is written through.
    let ask = sim.next_ask();
    sim.send(Event::BeginLinkedWrite {
        ask, project: elsewhere(), folder_id: Some("folder-0".into()), generation, dir: Dir::new("/uart"),
        target: WriteTarget::Root(Default::default()),
    });
    let Some(Answer::Leased { permit }) = sim.answer(ask) else { panic!("linked checkout of the second folder") };
    assert_eq!(sim.state.writers[&permit].dir, Some(Dir::new("/uart")));
    assert_eq!(sim.state.writers[&permit].space, Some(Dir::new("/next/.git")));
    let busy = sim.intent(Intent::DetachFolder {
        project: elsewhere(), page: 0, instance: "ws-b#1".into(), folder_id: "folder-0".into(),
    });
    assert_eq!(sim.refusal(busy), Some(Refusal::Busy));
    sim.send(Event::WriteEnded { permit });
    let next = sim.state.world.projects[&elsewhere()].folders[1].clone();
    let Answer::Leased { permit } = write(&mut sim, old) else { panic!("unchanged first folder") };
    let busy = sim.intent(detach());
    assert_eq!(sim.refusal(busy), Some(Refusal::Busy));
    assert_eq!(sim.state.writers[&permit].dir, Some(Dir::new("/b")));
    assert_eq!(sim.state.plugin_roots().0[&elsewhere()].folders["root"].generation, plugin);
    sim.send(Event::WriteEnded { permit });

    let refused = sim.intent(detach());
    assert_eq!(write(&mut sim, old), Answer::refused(Refusal::Busy));
    assert!(!sim.state.plugin_roots().0[&elsewhere()].folders.contains_key("root"));
    sim.reply(|cmd| matches!(cmd, Cmd::DetachFolder { .. }), Outcome::Rejected { why: why("failed") });
    assert!(matches!(sim.refusal(refused), Some(Refusal::Rejected { .. })));
    assert_ne!(sim.state.plugin_roots().0[&elsewhere()].folders["root"].generation, plugin);
    assert_eq!(selected(&mut sim), Answer::refused(Refusal::TargetLeaving));
    assert_eq!(write(&mut sim, old), Answer::refused(Refusal::TargetLeaving));

    let removing = sim.intent(detach());
    let id = sim.pending().pop().unwrap().id;
    let ask = sim.next_ask();
    let read = queries::FolderUsageRead {
        page: 0, seq: sim.state.starts.facts.as_ref().unwrap().seq, project: elsewhere(),
        instance: "ws-b#1".into(), folder_id: "root".into(),
        history: migration::SessionHistory { records: BTreeMap::new(), garbage: 0, foreign: 0, ambiguous: vec![] },
        journal_lines: Some(0), supports_resume: BTreeMap::new(),
    };
    sim.send(Event::BeginDetach { ask, id, read: Box::new(read), usage: queries::FolderUsage::Free });
    assert_eq!(sim.accepted_op(ask), id.op);
    sim.apply(|cmd| matches!(cmd, Cmd::DetachFolder { .. }));
    sim.facts(|facts| {
        facts.projects.get_mut(&elsewhere()).unwrap().folders.remove("root");
    });
    assert!(managed::protected(&sim.state, None).contains(&Dir::new("/b")));
    assert_eq!(sim.answer(removing), None);
    sim.save();
    sim.accepted_op(removing);
    assert_eq!(sim.state.world.projects[&elsewhere()].folders, [next]);
    assert_eq!(sim.state.plugin_roots().0[&elsewhere()].folders, BTreeMap::from([("folder-0".into(), other)]));
    assert_eq!(write(&mut sim, old), Answer::refused(Refusal::Busy));
}

#[test]
fn project_creation_replays_the_same_folders_until_the_new_page_saves_them() {
    let mut sim = Sim::booted();
    let ask = sim.intent(serde_json::from_value(json!({
        "kind": "createProject", "project": "made", "name": " old ", "folders": ["/old/"], "worktreeBase": "   "
    })).unwrap());
    sim.inspect(|_| {});
    let original = sim.pending().pop().unwrap();
    let Cmd::AddProject { draft, .. } = &original.cmd else { panic!("deck write") };
    assert_eq!(draft.name, "old");
    assert_eq!(draft.worktree_base_dir, None);
    assert_eq!(draft.folders[0].path, Dir::new("/old"));
    sim.reply(|_| true, Outcome::Applied { revision: None });
    assert_eq!(sim.answer(ask), None);
    sim.apply(|_| true);
    let next = sim.next_ask();
    sim.send(Event::ActivatePage { ask: next, page: 1 });
    assert_eq!(sim.pending(), vec![original.clone()]);
    sim.save();
    assert_eq!(sim.answer(ask), None);
    let revision = Revision(sim.revision + 1);
    sim.send(Event::Page { page: 1, event: PageEvent::Answered {
        id: original.id, outcome: Outcome::Unchanged { revision: Some(revision) },
    } });
    assert_eq!(sim.answer(ask), None);
    sim.send(Event::Page { page: 1, event: PageEvent::DeckSaved { revision } });
    sim.accepted_op(ask);
}

#[test]
fn plugin_roots_and_native_writes_wait_for_a_saved_project() {
    let mut sim = Sim::starting(root_facts());
    let id = ProjectId("new".into());
    let ask = sim.intent(Intent::CreateProject {
        project: id.clone(), name: "new".into(), worktree_base: None,
        folders: vec!["/new".into(), "/notes".into()],
    });
    sim.inspect(|_| {});
    sim.apply(|cmd| matches!(cmd, Cmd::AddProject { .. }));
    assert_eq!(sim.answer(ask), None);
    let first = sim.intent(Intent::CreateTeam {
        project: id.clone(), team: team("first"), site: Site::Existing { cwd: Dir::new("/new") }, draft: draft(), members: vec![draft()],
    });
    assert_eq!(sim.refusal(first), Some(Refusal::Busy));
    sim.facts(|facts| {
        facts.projects.insert(id.clone(), start::StartProject {
            instance: "new#1".into(), assigned_at: facts.deck_rev, archived: None, teams: BTreeMap::new(),
            folders: [("folder-0", "/new"), ("folder-1", "/notes")].into_iter().flat_map(|(id, path)| starts_at(id, path)).collect(),
        });
    });
    assert!(!sim.state.live_roots().0.contains_key(&id));
    assert!(!sim.state.plugin_roots().0.contains_key(&id));
    let launch = sim.next_ask();
    sim.send(Event::Lease { ask: launch, lease: LeaseAsk::Launch {
        project: id.clone(), owner: LaunchOwner::Plugin { plugin: "run".into(), project: id.clone() }, dir: Some(Dir::new("/new")),
    } });
    assert_eq!(sim.refusal(launch), Some(Refusal::Busy));
    sim.save();
    sim.accepted_op(ask);
    let paths = |folders: &BTreeMap<String, keepdeck_lifecycle_api::LiveDirectory>| folders.values().map(|at| at.cwd.clone()).collect::<Vec<_>>();
    assert_eq!(paths(&sim.state.live_roots().0[&id].folders), ["/new", "/notes"]);
    assert_eq!(paths(&sim.state.plugin_roots().0[&id].folders), ["/new", "/notes"]);
}

#[test]
fn plugin_roots_and_native_writes_revoke_on_disagreement_even_if_the_folder_returns() {
    let mut sim = Sim::starting(root_facts());
    let begin = |sim: &mut Sim, generation| {
        let ask = sim.next_ask();
        sim.send(Event::BeginRootWrite { ask, project: elsewhere(), team: None, folder_id: Some("root".into()), generation, registration: None, claim: Default::default() });
        sim.answer(ask).unwrap()
    };
    let live = sim.state.live_roots().0[&elsewhere()].folders["root"].generation;
    let plugins = sim.state.plugin_roots().clone();
    sim.state.world.projects.get_mut(&elsewhere()).unwrap().folders.push(plain("second", "/second", None));
    sim.facts(|_| {});
    assert!(std::sync::Arc::ptr_eq(&plugins.0, &sim.state.plugin_roots().0));
    let Answer::Leased { permit } = begin(&mut sim, live) else { panic!("unchanged first folder") };
    // Only the page shows the proposed change. World never confirmed it.
    sim.facts(|facts| root_of(facts, &elsewhere()).cwd = "/second".into());
    assert!(sim.state.plugin_roots().0[&elsewhere()].folders.is_empty());
    assert_eq!(begin(&mut sim, live), Answer::refused(Refusal::Busy));
    sim.facts(|facts| root_of(facts, &elsewhere()).cwd = "/b".into());
    assert_ne!(plugins.0[&elsewhere()].folders["root"].generation, sim.state.plugin_roots().0[&elsewhere()].folders["root"].generation);
    assert_eq!(begin(&mut sim, live), Answer::refused(Refusal::TargetLeaving));
    assert_eq!(sim.state.writers[&permit].dir, Some(Dir::new("/b")));
    sim.send(Event::WriteEnded { permit });
    assert!(!sim.state.writers.contains_key(&permit));
    sim.facts(|facts| {
        let later = Revision(facts.deck_rev.0 + 1);
        root_of(facts, &elsewhere()).assigned_at = later;
    });
    assert!(sim.state.plugin_roots().0[&elsewhere()].folders.is_empty());
    assert!(sim.state.live_roots().0[&elsewhere()].folders.is_empty());
}

#[test]
fn live_roots_only_publish_matching_assignments_even_without_panes() {
    let mut sim = Sim::starting(root_facts());
    let first = sim.state.live_roots().clone();
    assert_eq!(first.0[&elsewhere()].folders["root"].cwd, "/b");
    assert_eq!(first.0[&test_project_id()].teams[&team("1")].cwd, "/wt/kd-app-1");
    assert!(!first.0[&test_project_id()].teams.contains_key(&team("r")));
    sim.facts(|facts| facts.active = Some(test_project_id()));
    assert!(std::sync::Arc::ptr_eq(&first.0, &sim.state.live_roots().0));
    sim.facts(|facts| root_of(facts, &elsewhere()).cwd = "/b ".into());
    assert!(sim.state.live_roots().0[&elsewhere()].folders.is_empty());
    sim.facts(|facts| root_of(facts, &elsewhere()).cwd = "/b".into());
    assert_ne!(sim.state.live_roots().0[&elsewhere()], first.0[&elsewhere()]);
    assert!(std::sync::Arc::ptr_eq(&sim.state.live_roots().0[&test_project_id()], &first.0[&test_project_id()]));
}

#[test]
fn live_roots_change_on_a_batched_return_or_new_instance_but_ignore_stale_facts() {
    let mut sim = Sim::starting(root_facts());
    let first = sim.state.live_roots().0[&test_project_id()].clone();
    let plugins = sim.state.plugin_roots().clone();
    sim.revision += 2;
    sim.facts(|facts| {
        let now = facts.deck_rev;
        facts.projects.get_mut(&test_project_id()).unwrap().assigned_at = now;
        root_of(facts, &test_project_id()).assigned_at = now;
    });
    let returned = sim.state.live_roots().0[&test_project_id()].clone();
    assert_ne!(plugins.0[&test_project_id()].folders["root"].generation, sim.state.plugin_roots().0[&test_project_id()].folders["root"].generation);
    assert_ne!(returned.folders["root"].generation, first.folders["root"].generation);
    assert_ne!(returned.teams[&team("1")].generation, first.teams[&team("1")].generation);
    sim.send(Event::StartFacts { facts: root_facts() });
    assert_eq!(returned, sim.state.live_roots().0[&test_project_id()]);
    let plugin = sim.state.plugin_roots().0[&test_project_id()].clone();
    sim.facts(|facts| facts.projects.get_mut(&test_project_id()).unwrap().instance = "ws-a#2".into());
    assert_ne!(returned.folders["root"].generation, sim.state.live_roots().0[&test_project_id()].folders["root"].generation);
    assert_ne!(plugin.folders["root"].generation, sim.state.plugin_roots().0[&test_project_id()].folders["root"].generation);
}

fn standalone(sim: &mut Sim, source: &str, destination: &str, branch: &str) -> AskId {
    standalone_from(sim, None, source, destination, branch)
}

fn standalone_from(sim: &mut Sim, location: Option<TeamId>, source: &str, destination: &str, branch: &str) -> AskId {
    use keepdeck_lifecycle_api::worktree::{Action, Request, Ticket};
    let ask = sim.next_ask();
    let live = &sim.state.live_roots().0[&test_project_id()];
    let root = location.as_ref().map_or(&live.folders["root"], |id| &live.teams[id]);
    let ticket = Ticket {
        repo: root.cwd.clone(), repo_link: location.as_ref().map(|_| registered()), path: source.into(), branch: Some(branch.into()), head: "head".into(),
        action: Action::Move { id: "linked".into(), path: destination.into() },
        common: (1, 2), source: Some((1, 3)), admin: Some((1, 4)), parent: Some((1, 5)),
        root: (1, 6), registration: 7, version: "version".into(),
    };
    sim.send(Event::ManageWorktree { ask, request: Box::new(Request {
        project: test_project_id(), folder_id: location.is_none().then(|| "root".into()), team: location, generation: root.generation, ticket,
    }) });
    ask
}

#[test]
fn standalone_holds_the_requesting_team_until_the_result_is_durable() {
    use keepdeck_lifecycle_api::worktree::Status;
    let mut sim = Sim::starting(root_facts());
    let ask = standalone_from(&mut sim, Some(team("1")), "/old", "/new", "topic");
    sim.flush_journals();
    let op = sim.owed().into_iter().find_map(|effect| match effect {
        Effect::ManageWorktree { op, .. } => Some(op),
        _ => None,
    }).unwrap();
    let close = sim.intent(disband("1", consent_for_team_1()));
    assert_eq!(sim.answer(close), Some(Answer::refused(Refusal::Busy)));
    assert!(sim.owed().iter().any(|e| matches!(e, Effect::ManageWorktree { .. })));
    sim.send(Event::WorktreeDone { op, result: Ok(Status::Completed) });
    assert_eq!(capture::disband_blocked(&sim.state, &test_project_id(), &team("1")), Some(Refusal::Busy));
    sim.flush_journals();
    assert_eq!(sim.answer(ask), Some(Answer::Worktree { op, result: Ok(Status::Completed) }));
    assert_eq!(capture::disband_blocked(&sim.state, &test_project_id(), &team("1")), None);
}

fn standalone_writer(sim: &mut Sim) -> Answer {
    let ask = sim.next_ask();
    let generation = sim.state.live_roots().0[&test_project_id()].folders["root"].generation;
    sim.send(Event::BeginRootWrite { ask, project: test_project_id(), team: None, folder_id: Some("root".into()), generation, registration: None, claim: Default::default() });
    sim.answer(ask).unwrap()
}

#[test]
fn standalone_respects_active_foreign_and_pending_locations_and_writers() {
    let mut sim = Sim::starting(root_facts());
    for path in ["/repo", "/wt", "/wt/kd-app-1", "/WT/KD-APP-1/sub", "/b"] {
        for (src, dst) in [(path, "/new"), ("/old", path)] {
            let ask = standalone(&mut sim, src, dst, "topic");
            assert_eq!(sim.answer(ask), Some(Answer::refused(Refusal::Busy)), "{src} to {dst}");
        }
    }
    let ask = standalone(&mut sim, "/old", "/new", "kd/app/1");
    assert_eq!(sim.answer(ask), Some(Answer::refused(Refusal::LocationHeld)));
    let Answer::Leased { permit } = standalone_writer(&mut sim) else { panic!("root writable") };
    let ask = standalone(&mut sim, "/old", "/new", "topic");
    assert_eq!(sim.answer(ask), Some(Answer::refused(Refusal::Busy)));
    sim.send(Event::WriteEnded { permit });
    sim.intent(Intent::CreateTeam { project: test_project_id(), team: team("n"), site: Site::New {
        place: Some(Place { path: Dir::new("/new"), branch: "made".into() }), base: None, source: from_root(),
    }, draft: draft(), members: vec![draft()] });
    let ask = standalone(&mut sim, "/old", "/new", "topic");
    assert_eq!(sim.answer(ask), Some(Answer::refused(Refusal::Busy)));
}

#[test]
fn standalone_holds_both_paths_until_the_result_is_durable_and_only_observes_on_reboot() {
    use keepdeck_lifecycle_api::worktree::Status;
    let mut sim = Sim::starting(root_facts());
    let teams = sim.state.world.teams.clone();
    let ask = standalone(&mut sim, "/old", "/new", "topic");
    assert_eq!(sim.answer(ask), None);
    assert!(!sim.owed().iter().any(|e| matches!(e, Effect::ManageWorktree { .. })));
    assert_eq!(standalone_writer(&mut sim), Answer::refused(Refusal::Busy));
    assert!(held_in(&sim.state, &test_project_id()).branches.contains("topic"));
    for path in ["/old", "/new/sub"] {
        let attach = sim.intent(Intent::CreateTeam { project: test_project_id(), team: team("n"), site: Site::Existing { cwd: Dir::new(path) }, draft: draft(), members: vec![draft()] });
        assert_eq!(sim.answer(attach), Some(Answer::refused(Refusal::LocationHeld)));
    }
    sim.flush_journals();
    let (&op, entry) = sim.disk.iter().next().unwrap();
    let restored = serde_json::from_slice(&serde_json::to_vec(entry).unwrap()).unwrap();
    assert!(sim.owed().iter().any(|e| matches!(e, Effect::ManageWorktree { recovering: false, protected, .. } if protected.contains(&Dir::new("/b")))));
    sim.send(Event::WorktreeDone { op, result: Ok(Status::Completed) });
    assert!(managed::reserved(&sim.state, &Dir::new("/old")));
    assert_eq!(sim.answer(ask), None);
    sim.flush_journals();
    assert_eq!(sim.answer(ask), Some(Answer::Worktree { op, result: Ok(Status::Completed) }));
    assert!(!held_in(&sim.state, &test_project_id()).branches.contains("topic"));
    assert_eq!(sim.state.world.teams, teams);
    assert!(sim.disk.is_empty());

    let mut recovered = Sim::booted_with(start_deck(), vec![restored]);
    recovered.drive();
    assert!(recovered.owed().iter().any(|e| matches!(e, Effect::ManageWorktree { recovering: true, .. })));
    recovered.send(Event::WorktreeDone { op, result: Ok(Status::Unknown) });
    recovered.flush_journals();
    assert!(recovered.warnings().contains(&Warning::WorktreeRecovery { op, path: Dir::new("/old"), result: Ok(Status::Unknown) }));
    assert!(matches!(recovered.disk[&op].commands.as_slice(), [sent] if !sent.settled
        && matches!(&sent.command.cmd, Cmd::WorktreeRecovery { path, partial: false, .. } if path == &Dir::new("/old"))));
    assert!(!recovered.owed().iter().any(|e| matches!(e, Effect::ManageWorktree { .. })));
    let mut restarted = Sim::booted_with(start_deck(), vec![recovered.disk[&op].clone()]);
    restarted.drive();
    assert!(!restarted.owed().iter().any(|e| matches!(e, Effect::ManageWorktree { .. })));
    assert_eq!(restarted.carried.iter().filter(|cmd| matches!(cmd, Cmd::WorktreeRecovery { .. })).count(), 1);
    assert!(restarted.disk.is_empty());
    recovered.drive();
    assert_eq!(recovered.carried.iter().filter(|cmd| matches!(cmd, Cmd::WorktreeRecovery { .. })).count(), 1);
    assert!(recovered.disk.is_empty());
    let mut baseline = Sim::booted_with(start_deck(), Vec::new());
    baseline.drive();
    assert_eq!(recovered.cleaned, baseline.cleaned, "only the usual store reconciliation");
}

#[test]
fn standalone_rejects_late_placement_aliases_without_changing_the_running_worker() {
    let mut sim = Sim::starting(root_facts());
    standalone(&mut sim, "/old", "/new", "topic");
    sim.flush_journals();
    let worker = |sim: &Sim| sim.owed().into_iter().find(|e| matches!(e, Effect::ManageWorktree { .. })).unwrap();
    let before = worker(&sim);
    for alias in ["/old", "/new/sub"] {
        let ask = sim.intent(Intent::CreateProject {
            project: ProjectId("other".into()), name: "other".into(), worktree_base: None,
            folders: vec!["/free".into(), "/alias".into()],
        });
        sim.inspect(|result| result.as_mut().unwrap().selected[1].resolved = Dir::new(alias));
        assert_eq!(sim.refusal(ask), Some(Refusal::LocationHeld), "{alias}");
    }
    let ask = sim.next_ask();
    sim.send(Event::Assigning { ask, intent: add_folder("/alias"), candidates: vec![], numbers: vec![], resolved: Some(Dir::new("/free")) });
    sim.inspect(|result| result.as_mut().unwrap().selected[0].resolved = Dir::new("/new/sub"));
    assert_eq!(sim.refusal(ask), Some(Refusal::LocationHeld));
    assert_eq!(worker(&sim), before);
}

#[test]
fn standalone_never_dispatches_after_a_failed_first_write() {
    let mut sim = Sim::starting(root_facts());
    let ask = standalone(&mut sim, "/old", "/new", "topic");
    let (op, attempt) = sim.owed().into_iter().find_map(|effect| match effect {
        Effect::WriteJournal { op, attempt, .. } => Some((op, attempt)),
        _ => None,
    }).unwrap();
    sim.send(Event::JournalWritten { op, attempt, result: Err("full".into()) });
    assert!(!sim.owed().iter().any(|e| matches!(e, Effect::ManageWorktree { .. })));
    sim.flush_journals();
    assert_eq!(sim.answer(ask), Some(Answer::refused(Refusal::JournalUnavailable)));
    assert!(!managed::reserved(&sim.state, &Dir::new("/new")));
}

#[test]
fn standalone_rechecks_the_live_assignment_after_journaling() {
    use keepdeck_lifecycle_api::worktree::Failure;
    let mut sim = Sim::starting(root_facts());
    let ask = standalone(&mut sim, "/old", "/new", "topic");
    sim.facts(|facts| facts.projects.get_mut(&test_project_id()).unwrap().instance = "reassigned".into());
    sim.flush_journals();
    assert!(matches!(sim.answer(ask), Some(Answer::Worktree { result: Err(Failure::Stale), .. })));
    assert!(sim.disk.is_empty());
}

#[test]
fn nested_write_excludes_other_placements_until_release_and_rechecks_occupancy() {
    let mut sim = Sim::starting(root_facts());
    let generation = sim.state.live_roots().0[&test_project_id()].folders["root"].generation;
    let begin = |sim: &mut Sim, relative: &str| {
        let ask = sim.next_ask();
        sim.send(Event::BeginNestedWrite {
            ask, project: test_project_id(), team: None, folder_id: Some("root".into()), generation, relative: relative.into(),
            registration: None, resolved: Some(Dir::new("/physical/vendor/lib")),
        });
        sim.answer(ask).unwrap()
    };
    assert_eq!(begin(&mut sim, "../b"), Answer::refused(Refusal::LocationHeld));
    let Answer::NestedLease { permit, protected } = begin(&mut sim, "vendor/lib") else { panic!("free child") };
    assert!(protected.contains(&Dir::new("/wt/kd-app-1")));
    let placement = |sim: &mut Sim, intent, resolved: Option<&str>| {
        let ask = sim.next_ask();
        let numbers = sim.numbers();
        sim.send(Event::Assigning { ask, intent, candidates: Vec::new(), numbers, resolved: resolved.map(Dir::new) });
        sim.refusal(ask)
    };
    let project = sim.intent(Intent::CreateProject {
        project: ProjectId("alias".into()), name: "alias".into(), worktree_base: None, folders: vec!["/alias/lib".into()],
    });
    sim.inspect(|result| result.as_mut().unwrap().selected[0].resolved = Dir::new("/physical/vendor/lib"));
    assert_eq!(sim.refusal(project), Some(Refusal::LocationHeld));
    let team_alias = Intent::CreateTeam {
        project: test_project_id(), team: team("alias"), site: Site::Existing { cwd: Dir::new("/alias/lib/sub") },
        draft: draft(), members: vec![draft()],
    };
    assert_eq!(placement(&mut sim, team_alias.clone(), Some("/physical/vendor/lib/sub")), Some(Refusal::LocationHeld));
    assert_eq!(placement(&mut sim, team_alias, None), Some(Refusal::Busy));
    let dir = Dir::new("/repo/vendor/LIB/inner");
    let attach = |sim: &mut Sim| sim.intent(Intent::CreateTeam {
        project: test_project_id(), team: team("nested"), site: Site::Existing { cwd: dir.clone() },
        draft: draft(), members: vec![draft()],
    });
    let ask = attach(&mut sim);
    assert!(matches!(sim.answer(ask), Some(Answer::Refused { .. })));
    sim.send(Event::WriteEnded { permit });
    sim.attach(test_project_id(), "nested", dir.as_str());
    let ask = attach(&mut sim);
    assert!(!matches!(sim.answer(ask), Some(Answer::Refused { .. })));
    assert_eq!(begin(&mut sim, "vendor/lib"), Answer::refused(Refusal::Busy));
}

#[test]
fn root_write_reserves_branch_names_until_release_without_rebinding_a_team() {
    let mut sim = Sim::starting(root_facts());
    sim.state.world.projects.get_mut(&test_project_id()).unwrap().folders[0].common = Some(Dir::new("/repo/.git"));
    sim.state.world.projects.get_mut(&elsewhere()).unwrap().folders[0].common = Some(Dir::new("/b/.git"));
    let begin = |sim: &mut Sim, location: Option<TeamId>, names: &[&str], changes_attachment| {
        let live = &sim.state.live_roots().0[&test_project_id()];
        let generation = location.as_ref().map_or(live.folders["root"].generation, |id| live.teams[id].generation);
        let ask = sim.next_ask();
        let claim = keepdeck_lifecycle_api::BranchClaim {
            names: names.iter().map(|name| name.to_string()).collect(),
            changes_attachment,
            ..Default::default()
        };
        let folder_id = location.is_none().then(|| "root".into());
        sim.send(Event::BeginRootWrite { ask, project: test_project_id(), registration: location.as_ref().map(|_| registered()), team: location, folder_id, generation, claim });
        sim.answer(ask).unwrap()
    };
    let denied = Answer::refused(Refusal::LocationHeld);
    assert_eq!(begin(&mut sim, None, &["kd/app/1", "other"], false), denied);
    assert_eq!(begin(&mut sim, None, &["kd/app"], false), denied);
    assert_eq!(begin(&mut sim, None, &["kd/app/1/sub"], false), denied);
    assert_eq!(begin(&mut sim, Some(team("1")), &[], true), denied);
    let Answer::Leased { permit } = begin(&mut sim, None, &["old", "new"], false) else { panic!("free names") };
    assert_eq!(begin(&mut sim, None, &["new"], true), denied);
    assert_eq!(begin(&mut sim, None, &["NEW/detail"], false), denied);
    assert!(held_in(&sim.state, &test_project_id()).branches.contains("old"));
    assert!(!held_in(&sim.state, &elsewhere()).branches.contains("old"));
    sim.send(Event::WriteEnded { permit });
    assert!(!held_in(&sim.state, &test_project_id()).branches.contains("old"));
    assert!(matches!(begin(&mut sim, None, &["new"], true), Answer::Leased { .. }));
}

#[test]
fn moving_a_tip_exempts_only_the_requesting_teams_exact_attachment() {
    let mut sim = Sim::starting(root_facts());
    let begin = |sim: &mut Sim, location: Option<TeamId>, names: &[&str], updates_tip| {
        let live = &sim.state.live_roots().0[&test_project_id()];
        let generation = location.as_ref().map_or(live.folders["root"].generation, |id| live.teams[id].generation);
        let ask = sim.next_ask();
        let claim = keepdeck_lifecycle_api::BranchClaim {
            names: names.iter().map(|name| name.to_string()).collect(),
            updates_tip,
            ..Default::default()
        };
        let folder_id = location.is_none().then(|| "root".into());
        sim.send(Event::BeginRootWrite { ask, project: test_project_id(), registration: location.as_ref().map(|_| registered()), team: location, folder_id, generation, claim });
        sim.answer(ask).unwrap()
    };
    let denied = Answer::refused(Refusal::LocationHeld);
    let own = &["kd/app/1"];
    assert_eq!(begin(&mut sim, None, own, true), denied);
    assert_eq!(begin(&mut sim, Some(team("1")), own, false), denied);
    for wrong in [&[][..], &["foreign"], &["kd/app/1", "extra"]] {
        assert_eq!(begin(&mut sim, Some(team("1")), wrong, true), denied);
    }
    let Answer::Leased { permit } = begin(&mut sim, Some(team("1")), own, true) else { panic!("reset") };
    assert_eq!(begin(&mut sim, Some(team("1")), own, true), denied);
    sim.send(Event::WriteEnded { permit });
    assert!(matches!(begin(&mut sim, Some(team("1")), own, true), Answer::Leased { .. }));
}

#[test]
fn a_delayed_branch_read_blocks_new_names_until_its_plan_holds_only_the_owned_branch() {
    for (origin, busy) in [(Some("/shared"), true), (Some("/different"), false), (None, true)] {
        let mut sim = Sim::starting(root_facts());
        sim.state.world.projects.get_mut(&test_project_id()).unwrap().folders[0].common = Some(Dir::new("/first"));
        sim.state.receipts[0].ticket.repo = Dir::new("/second");
        sim.state.receipts[0].ticket.plan.as_mut().unwrap().common = Dir::new(origin.unwrap_or("/shared"));
        sim.state.world.projects.get_mut(&elsewhere()).unwrap().folders[0].common = origin.map(|_| Dir::new("/shared"));
        let begin = |sim: &mut Sim, name: &str| {
            let ask = sim.next_ask();
            let generation = sim.state.live_roots().0[&elsewhere()].folders["root"].generation;
            let claim = keepdeck_lifecycle_api::BranchClaim { names: vec![name.into()], ..Default::default() };
            sim.send(Event::BeginRootWrite { ask, project: elsewhere(), team: None, folder_id: Some("root".into()), generation, registration: None, claim });
            sim.answer(ask).unwrap()
        };
        let Answer::Leased { permit } = begin(&mut sim, "feature") else { panic!("before close") };
        let mut consent = consent_for_team_1();
        consent.folders[0].repo = Dir::new("/second");
        sim.close(disband("1", consent));
        for _ in 0..4 {
            sim.write_journals();
            sim.apply(|_| true);
            sim.save();
            for effect in sim.owed() {
                if let Effect::Stop { session, .. } = effect {
                    sim.send(Event::SessionEnded { session });
                }
            }
        }
        let reading = sim.owed().iter().any(|e| matches!(e, Effect::ReadBranches { .. }));
        assert_eq!(reading, !busy, "an earlier writer in the same repository must finish first");
        sim.send(Event::WriteEnded { permit });
        let (op, path) = sim.owed().into_iter().find_map(|e| match e {
            Effect::ReadBranches { op, path, .. } => Some((op, path)),
            _ => None,
        }).expect("read before cleanup");
        if !busy {
            assert!(matches!(begin(&mut sim, "feature"), Answer::Leased { .. }));
            continue;
        }
        assert_eq!(begin(&mut sim, "feature"), Answer::refused(Refusal::Busy));
        sim.send(Event::BranchesRead { op, path, result: Ok(vec![("feature".into(), "a".repeat(40))]) });
        assert_eq!(begin(&mut sim, "kd/app/1"), Answer::refused(Refusal::LocationHeld));
        assert!(matches!(begin(&mut sim, "feature"), Answer::Leased { .. }));
        assert!(matches!(begin(&mut sim, "free"), Answer::Leased { .. }));
    }
}

#[test]
fn a_root_write_holds_the_original_repository_when_its_project_moves() {
    for origin in [Some(Dir::new("/repo/.git")), None] {
        let mut sim = Sim::starting(root_facts());
        sim.state.world.projects.get_mut(&test_project_id()).unwrap().folders[0].common = Some(Dir::new("/repo/.git"));
        sim.state.world.projects.get_mut(&elsewhere()).unwrap().folders[0].common = origin;
        let generation = sim.state.live_roots().0[&elsewhere()].folders["root"].generation;
        let ask = sim.next_ask();
        let claim = keepdeck_lifecycle_api::BranchClaim { names: vec!["topic".into()], ..Default::default() };
        sim.send(Event::BeginRootWrite { ask, project: elsewhere(), team: None, folder_id: Some("root".into()), generation, registration: None, claim });
        let Some(Answer::Leased { permit }) = sim.answer(ask) else { panic!("writer") };
        moved_project(&mut sim, "/other", Some(Dir::new("/other/.git")));
        assert_eq!(sim.state.world.projects[&elsewhere()].folders[0].path, Dir::new("/other"));
        assert!(held_in(&sim.state, &test_project_id()).holds_branch("topic"));
        let busy = standalone(&mut sim, "/old", "/new", "different");
        assert_eq!(sim.answer(busy), Some(Answer::refused(Refusal::Busy)));
        sim.send(Event::WriteEnded { permit });
        assert!(!held_in(&sim.state, &test_project_id()).holds_branch("topic"));
    }
}

#[test]
fn root_write_follows_one_attachment_and_holds_it_past_teardown_timeouts() {
    let mut sim = Sim::starting(root_facts());
    let begin = |sim: &mut Sim, generation| {
        let ask = sim.next_ask();
        sim.send(Event::BeginRootWrite { ask, project: test_project_id(), team: Some(team("1")), folder_id: None, generation, registration: Some(registered()), claim: Default::default() });
        sim.answer(ask).unwrap()
    };
    let generation = |sim: &Sim| sim.state.live_roots().0[&test_project_id()].teams[&team("1")].generation;
    let old = generation(&sim);
    sim.revision += 1;
    sim.facts(|facts| facts.projects.get_mut(&test_project_id()).unwrap().teams.get_mut(&team("1")).unwrap().assigned_at = facts.deck_rev);
    assert_eq!(begin(&mut sim, old), Answer::refused(Refusal::TargetLeaving));
    let current = generation(&sim);
    let Answer::Leased { permit } = begin(&mut sim, current) else { panic!("current root refused") };
    let ask = sim.close(disband("1", consent_for_team_1()));
    assert_eq!(begin(&mut sim, current), Answer::refused(Refusal::Busy));
    sim.drive();
    let Some(Answer::Accepted { op, .. }) = sim.answer(ask) else { panic!("close refused") };
    sim.send(Event::Timer(Timer::Leases { op }));
    sim.drive();
    let removed = |sim: &Sim| sim.cleaned.iter().any(|step| matches!(step, Clean::Checkout { ticket, .. } if ticket.path.as_str() == "/wt/kd-app-1"));
    assert!(!removed(&sim));
    sim.send(Event::WriteEnded { permit });
    sim.drive();
    assert!(removed(&sim));
}

#[test]
fn live_roots_revoke_before_cleanup_and_never_fall_back_to_a_project_folder() {
    let mut sim = Sim::starting(root_facts());
    let before = sim.state.live_roots().0[&test_project_id()].clone();
    let ask = sim.close(disband("1", consent_for_team_1()));
    assert_eq!(sim.refusal(ask), None);
    assert!(sim.state.world.teams.contains_key(&team("1")));
    assert!(!sim.state.live_roots().0[&test_project_id()].teams.contains_key(&team("1")));
    assert_eq!(before.folders["root"], sim.state.live_roots().0[&test_project_id()].folders["root"]);
    sim.drive();
    assert!(!sim.state.live_roots().0[&test_project_id()].teams.contains_key(&team("1")));
    sim.intent(Intent::Archive { project: test_project_id() });
    assert!(!sim.state.live_roots().0.contains_key(&test_project_id()));
    assert!(sim.state.live_roots().0.contains_key(&elsewhere()));
}

#[test]
fn live_roots_revoke_when_the_lifecycle_moves_first() {
    let mut sim = Sim::starting(root_facts());
    let before = sim.state.live_roots().0[&elsewhere()].clone();
    moved_project(&mut sim, "/other", None);
    assert!(sim.state.live_roots().0[&elsewhere()].folders.is_empty());
    sim.facts(|facts| root_of(facts, &elsewhere()).cwd = "/other".into());
    moved_project(&mut sim, "/b", None);
    sim.facts(|facts| root_of(facts, &elsewhere()).cwd = "/b".into());
    assert_ne!(before.folders["root"].generation, sim.state.live_roots().0[&elsewhere()].folders["root"].generation);
}
