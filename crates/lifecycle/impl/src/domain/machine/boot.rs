//! Boot: the barrier, the handshake, the operations the journal left, and
//! the reconciliation that does what the deck's watcher used to do after a
//! load.

use super::create::{Create, CreateStage, Fork, ForkStage};
use super::teardown::{TearPhase, Teardown, Unheld};
use super::start::StartFacts;
use super::{Book, Clean, Effect, Event, Forgotten, Fx, Kind, Op, Sent, State};
use crate::domain::command::{Cmd, Outcome};
use crate::domain::ids::{AskId, Counter, OpId, PaneId, TeamId};
use crate::domain::journal::{Entry, Step, Target, Ticket, Work};
use crate::domain::model::{self, Answer, Draft, Refusal, Site};
use crate::domain::world::{DeckFacts, TeamAt, TeamAtFacts, World};
use keepdeck_fsm::Owed;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// How the deck loaded: the lifecycle's api offers it, as the arrangement
/// hears it too.
pub use keepdeck_lifecycle_api::Load;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Boot {
    /// Started; the deck has not loaded yet.
    Waiting { journal: Vec<Entry> },
    Ready { load: Load },
}

impl Boot {
    /// The barrier is down.
    pub fn open(&self) -> bool {
        matches!(self, Boot::Ready { load: Load::Loaded | Load::Quarantined })
    }

    /// Removals and reconciliation may run.
    pub fn cleans(&self) -> bool {
        matches!(self, Boot::Ready { load: Load::Loaded })
    }
}

/// Boot's reconciliation: the stores' data of workspaces that are neither on
/// the deck nor in the journal, the tasks of absent teams, the mail of absent
/// panes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Reconcile {
    pub workspaces: Vec<crate::domain::ids::WorkspaceId>,
    pub done: bool,
}

/// `starts`: the page's first facts about its panes — none leaves the
/// starts off for this launch.
pub fn handshake(state: &mut State, ask: AskId, deck: DeckFacts, load: Load, starts: Option<StartFacts>, candidates: Vec<String>, fx: &mut Fx) {
    let journal = match &state.boot {
        Boot::Waiting { journal } => journal.clone(),
        Boot::Ready { .. } => return fx.answer(ask, Answer::refused(Refusal::Busy)),
    };
    state.world = World::from_facts(&deck);
    state.boot = Boot::Ready { load };
    state.facts_page = state.page;
    state.starts.facts = starts;
    if !matches!(load, Load::Loaded | Load::Quarantined) {
        return fx.answer(ask, Answer::Booted { finishing: Vec::new() });
    }
    let journal_panes = journal.iter().flat_map(entry_panes);
    // A seat the deck could not show keeps its number for when it returns.
    let granted = state.roster().into_iter().flat_map(|roster| roster.panes());
    state.next.pane = Counter::above(state.world.panes.keys().copied().chain(journal_panes).chain(granted).map(|pane| pane.0));
    let closing = Closing::of(&journal);
    let mut finishing = Vec::new();
    for entry in &journal {
        if let Some(op) = restore(state, entry, &journal, &closing, &deck) {
            state.ops.insert(entry.op, op);
            finishing.push(entry.op);
        }
    }
    // A creation the deck saved as going on, with no entry behind it, is a
    // failed one with Retry — as today.
    for ws in &deck.workspaces {
        for team in &ws.teams {
            let TeamAtFacts::Provisioning { path, branch } = &team.at else { continue };
            let row = state.world.teams.get_mut(&team.id).expect("from the facts");
            if matches!(row.at, TeamAt::Creating { .. }) {
                continue;
            }
            let branch = branch.clone().unwrap_or_else(|| path.as_str().rsplit('/').next().unwrap_or_default().to_owned());
            row.at = TeamAt::Failed { ticket: Ticket { repo: ws.cwd.clone(), path: path.clone(), branch, base: None } };
        }
        // An archive the deck says was under way, with no entry: finished.
        if ws.archiving && !journal.iter().any(|entry| entry.workspace == ws.id && matches!(entry.work, Work::Archive { .. })) {
            let id = state.mint_op();
            let mut teardown = Teardown::new(model::Teardown::Archive, Target::Workspace, Vec::new(), Vec::new(), model::Consent::default());
            teardown.capture(&state.world, &ws.id);
            teardown.restored = true;
            teardown.phase = TearPhase::Journaling;
            let op = Op { workspace: ws.id.clone(), ask: None, book: Some(Book::default()), sent: Vec::new(), kind: Kind::Teardown(Box::new(teardown)), owed: false };
            state.ops.insert(id, op);
            finishing.push(id);
        }
    }
    if load == Load::Loaded {
        let mut live: Vec<_> = state.world.workspaces.keys().cloned().collect();
        live.extend(journal.iter().map(|entry| entry.workspace.clone()));
        live.sort();
        live.dedup();
        let id = state.mint_op();
        // The one operation of no workspace: it keeps the stores to every
        // live one. It runs on the operations' own machinery — commands,
        // a step, its end — and no workspace's lookup ever matches it.
        let mut op = Op {
            workspace: crate::domain::ids::WorkspaceId(String::new()),
            ask: None,
            book: None,
            sent: Vec::new(),
            kind: Kind::Reconcile(Reconcile { workspaces: live, done: false }),
            owed: false,
        };
        if let Some(facts) = &state.starts.facts {
            let missing = state.assignments.restore(&state.world, facts, candidates);
            if !missing.is_empty() {
                state.registration.issue(id, missing.values().cloned());
                op.send(Cmd::IdentifyAssignments { assignments: missing });
            }
        }
        op.send(Cmd::RetainPanes { panes: state.world.panes.keys().copied().collect() });
        state.ops.insert(id, op);
    }
    fx.answer(ask, Answer::Booted { finishing });
}

fn entry_panes(entry: &Entry) -> Vec<PaneId> {
    let mut panes = match &entry.work {
        Work::Close { panes, .. } | Work::Archive { panes } => panes.clone(),
        Work::Fork { pane, .. } => vec![*pane],
        Work::Create { .. } | Work::RemoveUnheld { .. } | Work::ManageWorktree { .. } => Vec::new(),
    };
    for sent in &entry.commands {
        match &sent.command.cmd {
            Cmd::AddPane { pane, .. } | Cmd::RemovePane { pane, .. } | Cmd::MovePane { pane, .. } => panes.push(*pane),
            Cmd::AddTeam { members, .. } => panes.extend(members.iter().map(|member| member.pane)),
            _ => {}
        }
    }
    panes
}

/// What a close's entry forgets: what it ends — its membership final in the
/// entry, no deck needed. Part of the machine's state from its start, so the
/// commit check refuses a write for it before the deck has loaded and any
/// door has opened.
pub(super) fn forget_closed(forgotten: &mut Forgotten, entry: &Entry) {
    let Work::Close { target, teams, panes, .. } = &entry.work else { return };
    match target {
        Target::Workspace => {
            forgotten.workspaces.insert(entry.workspace.clone());
            forgotten.teams.extend(teams.iter().cloned());
        }
        Target::Team { .. } => forgotten.teams.extend(teams.iter().cloned()),
        Target::Agent { .. } => {}
    }
    forgotten.panes.extend(panes.iter().copied());
}

/// The close in the journal that took the creation `creation` over by the
/// person's consent to its ticket, while its entry does not hold the
/// ticket's checkout.
fn taken_over(journal: &[Entry], creation: OpId, ticket: &Ticket) -> Option<OpId> {
    journal.iter().find_map(|close| match &close.work {
        Work::Close { consent, .. } if consent.tickets.contains(&creation) && !consent.folders.iter().any(|folder| folder.path == ticket.path) => Some(close.op),
        _ => None,
    })
}

/// What the Closes on disk cover: what a creation or a fork made under one of
/// them is that Close's, by its consent — a team's, a workspace's, or an
/// agent's own pane.
struct Closing {
    teams: BTreeSet<TeamId>,
    workspaces: BTreeSet<crate::domain::ids::WorkspaceId>,
    panes: BTreeSet<PaneId>,
}

impl Closing {
    fn of(journal: &[Entry]) -> Closing {
        let mut closing = Closing { teams: BTreeSet::new(), workspaces: BTreeSet::new(), panes: BTreeSet::new() };
        for entry in journal {
            if let Work::Close { target, teams, panes, .. } = &entry.work {
                closing.teams.extend(teams.iter().cloned());
                closing.panes.extend(panes.iter().copied());
                if *target == Target::Workspace {
                    closing.workspaces.insert(entry.workspace.clone());
                }
            }
        }
        closing
    }

    /// A Close on disk covers this team of `entry`'s workspace.
    fn covers_team(&self, entry: &Entry, team: &TeamId) -> bool {
        self.teams.contains(team) || self.workspaces.contains(&entry.workspace)
    }
}

/// An operation from its entry. Its restored phase asks for its work again;
/// its commands not settled are asked again under the same ids — but a
/// plan's build, which only the launch that asked for it could hold, lapsed
/// with that launch and is never asked again, nor is what a fork asked of a
/// team that is no longer its own.
fn restore(state: &mut State, entry: &Entry, journal: &[Entry], closing: &Closing, deck: &DeckFacts) -> Option<Op> {
    // A receipt names a revision in a previous deck lifetime. If the
    // loaded rows disagree, require the idempotent change again before
    // releasing owners or cleaning up. Keep all original command indices.
    let still_needed = |cmd: &Cmd| match cmd {
        Cmd::RemovePane { pane, workspace } => state.world.panes.get(pane).is_some_and(|p| &p.workspace == workspace),
        Cmd::RemoveTeam { team, workspace } => state.world.teams.get(team).is_some_and(|t| &t.workspace == workspace),
        Cmd::RemoveWorkspace { workspace } => state.world.workspaces.contains_key(workspace),
        Cmd::MarkArchived { workspace, .. } => state.world.workspaces.get(workspace).is_some_and(|ws| !ws.archived),
        Cmd::SettleArchive { workspace, .. } => deck.workspaces.iter().any(|ws| &ws.id == workspace && (!ws.archived || ws.archiving)),
        _ => false,
    };
    let mut sent: Vec<Sent> = entry
        .commands
        .iter()
        .enumerate()
        .map(|(index, sent)| {
            let repeat = sent.settled && matches!(entry.work, Work::Close { .. } | Work::Archive { .. } | Work::Fork { .. })
                && still_needed(&sent.command.cmd)
                && !entry.commands[index + 1..].iter().any(|later| later.command.cmd == sent.command.cmd
                    || matches!((&sent.command.cmd, &later.command.cmd), (Cmd::SettleArchive { .. }, Cmd::SettleArchive { .. })));
            let outcome = match (&sent.rejected, sent.settled && !repeat) {
                (Some(why), _) => Some(Outcome::Rejected { why: why.clone() }),
                (None, true) => Some(Outcome::Unchanged { revision: None }),
                (None, false) => None,
            };
            let lapsed = outcome.is_none() && sent.command.cmd.builds_a_plan();
            let mut cmd = sent.command.cmd.clone();
            // The archive survives a relaunch. Its list of session-local
            // pauses must reach neither the page nor the world on replay.
            if let Cmd::MarkArchived { panes, park, .. } = &mut cmd {
                panes.clear();
                park.clear();
            }
            Sent { outcome, lapsed, ..Sent::new(cmd) }
        })
        .collect();
    let book = Some(Book { written: Some(entry.clone()), ..Book::default() });
    let kind = match &entry.work {
        Work::Close { target, teams, panes, consent, removals, space } => {
            let kind = match target {
                Target::Agent { .. } => model::Teardown::CloseAgent,
                Target::Team { .. } => model::Teardown::Disband,
                Target::Workspace => model::Teardown::CloseWorkspace,
            };
            let mut teardown = Teardown::new(kind, target.clone(), teams.clone(), panes.clone(), consent.clone());
            teardown.removals = removals.clone();
            // Older closes substituted the checkout path for an unknown
            // common directory. That path cannot rule out sibling writers.
            teardown.space = space.clone().filter(|dir| {
                !consent.folders.iter().any(|folder| &folder.repo == dir)
                    && !removals.iter().any(|removal| &removal.repo == dir)
            });
            teardown.joined = entry.joined.clone();
            teardown.done = entry.done.clone();
            teardown.restored = true;
            teardown.phase = TearPhase::Retiring;
            teardown.waited.retire = true;
            Kind::Teardown(Box::new(teardown))
        }
        Work::Archive { panes } => {
            let mut teardown = Teardown::new(model::Teardown::Archive, Target::Workspace, state.world.teams_of(&entry.workspace), panes.clone(), model::Consent::default());
            teardown.done = entry.done.clone();
            teardown.restored = true;
            teardown.phase = TearPhase::Retiring;
            teardown.waited.retire = true;
            Kind::Teardown(Box::new(teardown))
        }
        Work::Create { team, ticket } => {
            let mut create = Create::new(team.clone(), Draft(serde_json::Value::Null), Site::New { place: None, base: ticket.base.clone() }, Vec::new(), None, false);
            create.ticket = Some(ticket.clone());
            let on_deck = state.world.teams.contains_key(team);
            if closing.covers_team(entry, team) {
                create.abandoned = true;
                create.stage = CreateStage::Creating;
                match taken_over(journal, entry.op, ticket) {
                    // The person agreed to delete what this ticket made, and
                    // the close's entry does not hold the checkout yet — the
                    // launch died between git's answer and that write. Git
                    // is asked whether the checkout stands, and only then is
                    // it handed over; until the close's entry holds it, this
                    // entry stays its trace.
                    Some(close) => {
                        create.taken_by = Some(close);
                        create.find_only = true;
                    }
                    // Handed over already, or not agreed to: nothing is left
                    // for the creation to do.
                    None => create.created = true,
                }
            } else if on_deck {
                // `git worktree add` may have finished unrecorded: the
                // checkout at the ticket is this ticket's, and is picked up.
                create.retry = true;
                create.stage = CreateStage::Creating;
                if let Some(row) = state.world.teams.get_mut(team) {
                    row.at = TeamAt::Creating { op: entry.op, ticket: ticket.clone() };
                }
            } else {
                create.stage = CreateStage::Undoing;
            }
            Kind::Create(Box::new(create))
        }
        Work::Fork { pane, source, team, ticket, discard } => {
            // A restored fork only rolls back what made it onto disk.
            // Replaying its unconfirmed additions would create new rows
            // outside the rollback's capture, possibly in a deleted folder.
            for sent in &mut sent {
                if matches!(sent.cmd, Cmd::AddPane { .. } | Cmd::AddTeam { .. } | Cmd::SettleTeam { .. } | Cmd::FailTeam { .. }) {
                    sent.lapsed = true;
                }
            }
            // A build before this one let others land on a team its fork had
            // not bound. Standing in its folder with one of them, the team is
            // theirs now: the fork gives it up — its checkout and branch with
            // it — and takes back only its own pane and what its hook made.
            // One with no folder yet has no work of theirs in it and goes
            // whole, as the fork's.
            let shared = team.as_ref().is_some_and(|team| {
                state.world.teams.get(team).is_some_and(|row| matches!(row.at, TeamAt::Attached { .. }))
                    && state.world.members(team).iter().any(|member| member != pane)
            });
            // Leave commands for a shared team under their original ids
            // but never repeat them. The next journal drops the team
            // claim, so the same rule must hold on the following boot.
            if shared || team.is_none() {
                for sent in sent.iter_mut().filter(|sent| asks_of_others(&sent.cmd, *pane)) {
                    sent.lapsed = true;
                }
            }
            let made = team.as_ref().filter(|_| !shared).map(|team| {
                let mut create = Create::new(team.clone(), Draft(serde_json::Value::Null), Site::Root, Vec::new(), None, true);
                create.ticket = ticket.clone();
                create.created = true;
                create.stage = CreateStage::Creating;
                // Taken over by a Close whose entry is still on disk — its
                // team's, its workspace's or its own pane's — and the launch
                // died before this entry dropped the ticket: the checkout is
                // that Close's, never this fork's undo.
                create.abandoned = closing.covers_team(entry, team) || closing.panes.contains(pane);
                create
            });
            let landing = team.clone().or_else(|| state.world.panes.get(pane).map(|row| row.team.clone()));
            let mut fork = Fork::new(landing, *pane, Draft(serde_json::Value::Null), source.clone(), made, None);
            fork.discard = discard.clone();
            fork.done = entry.done.clone();
            // An open fork at boot did not finish; its hook died with the
            // launch that called it — or lives on, unseen, and is deleted
            // regardless.
            fork.stage = ForkStage::Undoing;
            fork.hook_ended = true;
            // Its rows are on the deck: its pane's, or those of the team made
            // for it — with its pane gone, that team's still go whole.
            fork.added = state.world.panes.contains_key(pane) || fork.create.as_ref().is_some_and(|create| state.world.teams.contains_key(&create.team));
            Kind::Fork(Box::new(fork))
        }
        Work::ManageWorktree { request, space } => {
            Kind::ManageWorktree(super::managed::Job::new(request.clone(), space.clone(), true))
        }
        Work::RemoveUnheld { path, tag, repo, discard } => {
            // An entry written before the repository was kept takes it from
            // its workspace, while that stands.
            let repo = repo.clone().or_else(|| state.world.workspaces.get(&entry.workspace).map(|ws| ws.cwd.clone()));
            let mut unheld = Unheld::new(path.clone(), tag.clone(), repo, *discard);
            unheld.done = entry.done.clone();
            unheld.answered = true;
            Kind::RemoveUnheld(unheld)
        }
    };
    Some(Op { workspace: entry.workspace.clone(), ask: None, book, sent, kind, owed: false })
}

/// A fork's command that asks something of a team as a whole, or of a pane
/// other than the fork's own `pane`. A fork asks nothing else of either.
fn asks_of_others(cmd: &Cmd, pane: PaneId) -> bool {
    match cmd {
        Cmd::RemoveTeam { .. } => true,
        Cmd::AddPane { pane: asked, .. } | Cmd::RemovePane { pane: asked, .. } | Cmd::Retire { pane: asked, .. } | Cmd::Release { pane: asked, .. } => *asked != pane,
        _ => false,
    }
}

pub fn advance_reconcile(state: &mut State, id: OpId, _fx: &mut Fx) {
    let op = &state.ops[&id];
    let Kind::Reconcile(reconcile) = &op.kind else { return };
    if reconcile.done && op.all_settled(state.saved) {
        super::finish(state, id);
    }
}

pub fn reconcile_done(reconcile: &mut Reconcile) {
    reconcile.done = true;
}

pub fn work(id: OpId, reconcile: &Reconcile, owed: Owed<Effect, Event>) -> Owed<Effect, Event> {
    if reconcile.done {
        return owed;
    }
    owed.run(Effect::Clean { op: id, step: Step::Stores, how: Clean::Retain { workspaces: reconcile.workspaces.clone() } })
}
