//! Boot: the barrier, the handshake, the operations the journal left, and
//! the reconciliation that does what the deck's watcher used to do after a
//! load.

use super::create::{Create, CreateStage, Fork, ForkStage, TeamMove};
use super::start::StartFacts;
use super::teardown::{TearPhase, Teardown, Unheld};
use super::{Book, Clean, Effect, Event, Forgotten, Fx, Kind, Op, Sent, State};
use crate::domain::command::{Cmd, Outcome, TeamPlace};
use crate::domain::ids::{AskId, OpId, PaneId, TeamId};
use crate::domain::journal::{Entry, Step, Target, Ticket, Work};
use crate::domain::model::{self, Answer, Draft, Refusal};
use crate::domain::world::{DeckFacts, TeamAt, World};
use keepdeck_fsm::Owed;
use serde::{Deserialize, Serialize};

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

/// Boot's reconciliation: the stores' data of projects that are neither on
/// the deck nor in the journal, the tasks of absent teams, the mail of absent
/// panes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Reconcile {
    pub projects: Vec<crate::domain::ids::ProjectId>,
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
    for id in &state.usage.panes {
        if let Some(pane) = state.world.panes.get_mut(id) {
            pane.start = None;
        }
    }
    state.boot = Boot::Ready { load };
    state.facts_page = state.page;
    state.starts.facts = starts;
    if !matches!(load, Load::Loaded | Load::Quarantined) {
        return fx.answer(ask, Answer::Booted { finishing: Vec::new() });
    }
    // A seat the deck could not show keeps its number for when it returns.
    let granted: Vec<_> = state.roster().into_iter().flat_map(|roster| roster.panes()).collect();
    state.named.extend(state.world.panes.keys().copied().chain(journal.iter().flat_map(entry_panes)).chain(granted));
    let mut finishing = Vec::new();
    for entry in &journal {
        if let Some(op) = restore(state, entry, &journal, &deck) {
            state.ops.insert(entry.op, op);
            finishing.push(entry.op);
        }
    }
    for project_record in &deck.projects {
        // An archive the deck says was under way, with no entry: finished.
        if project_record.archiving && !journal.iter().any(|entry| entry.project == project_record.id && matches!(entry.work, Work::Archive { .. })) {
            let id = state.mint_op();
            let mut teardown = Teardown::new(model::Teardown::Archive, Target::Project, Vec::new(), Vec::new(), model::Consent::default());
            teardown.capture(&state.world, &project_record.id);
            teardown.restored = true;
            teardown.phase = TearPhase::Journaling;
            let op = Op { project: project_record.id.clone(), ask: None, book: Some(Book::default()), sent: Vec::new(), kind: Kind::Teardown(Box::new(teardown)), owed: false };
            state.ops.insert(id, op);
            finishing.push(id);
        }
    }
    if load == Load::Loaded {
        let mut live: Vec<_> = state.world.projects.keys().cloned().collect();
        live.extend(journal.iter().map(|entry| entry.project.clone()));
        live.sort();
        live.dedup();
        let id = state.mint_op();
        // The one operation of no project: it keeps the stores to every
        // live one. It runs on the operations' own machinery — commands,
        // a step, its end — and no project's lookup ever matches it.
        let mut op = Op {
            project: crate::domain::ids::ProjectId(String::new()),
            ask: None,
            book: None,
            sent: Vec::new(),
            kind: Kind::Reconcile(Reconcile { projects: live, done: state.usage.unknown() }),
            owed: false,
        };
        if let Some(facts) = &state.starts.facts {
            let missing = state.assignments.restore(&state.world, facts, candidates);
            if !missing.is_empty() {
                state.registration.issue(id, missing.values().cloned());
                op.send(Cmd::IdentifyAssignments { assignments: missing });
            }
        }
        if !state.usage.unknown() {
            op.send(Cmd::RetainPanes { panes: state.world.panes.keys().copied().collect() });
        }
        state.ops.insert(id, op);
    }
    fx.answer(ask, Answer::Booted { finishing });
}

fn entry_panes(entry: &Entry) -> Vec<PaneId> {
    let mut panes = match &entry.work {
        Work::Close { panes, .. } | Work::Archive { panes } => panes.clone(),
        Work::Fork { pane, .. } => vec![*pane],
        Work::Create { .. } | Work::MoveTeam { .. } | Work::RemoveUnheld { .. } | Work::ManageWorktree { .. } => Vec::new(),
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
        Target::Project => {
            forgotten.projects.insert(entry.project.clone());
            forgotten.teams.extend(teams.iter().cloned());
        }
        Target::Team { .. } => forgotten.teams.extend(teams.iter().cloned()),
        Target::Agent { .. } => {}
    }
    forgotten.panes.extend(panes.iter().copied());
}

/// A ticket describes a request. Neither it nor a path and branch prove
/// that the checkout there now was made by this operation. A saved result
/// needs no further Git work, even if its receipt was lost.
fn creation_saved(state: &mut State, entry: &Entry, team: &TeamId, ticket: &Ticket) -> bool {
    let Some(row) = state.world.teams.get_mut(team).filter(|row| row.project == entry.project) else { return false };
    let Some((index, sent)) = entry.commands.iter().enumerate().next_back() else { return false };
    if sent.command.id.op != entry.op || sent.command.id.index as usize != index || sent.rejected.is_some() {
        return false;
    }
    match (&sent.command.cmd, &mut row.at) {
        (Cmd::SettleTeam { project, team: target, cwd, branch, .. }, TeamAt::Attached { cwd: saved, branch: saved_branch }) => {
            project == &entry.project && target == team && cwd == saved && cwd == &ticket.path
                && branch == saved_branch && branch.as_ref() == Some(&ticket.branch)
        }
        (Cmd::FailTeam { project, team: target, .. }, TeamAt::Failed { ticket: saved }) => {
            // Provisioning stores the request only. The last FailTeam in
            // this operation proves refusal before Git, never an Add error.
            if project != &entry.project || target != team || ticket.birth.is_some()
                || !ticket.same_request(saved)
                || ticket.plan.as_ref().is_some_and(|plan| plan.attempt.is_empty() || state.receipts.iter().any(|r| {
                    r.ticket.plan.as_ref().is_some_and(|p| p.attempt == plan.attempt)
                }))
            {
                return false;
            }
            saved.plan = ticket.plan.clone();
            true
        }
        _ => false,
    }
}

/// A successful worker may have persisted the receipt just before the
/// operation received its answer. Only this exact attempt may use it.
pub(super) fn receipt_of(state: &State, entry: &Entry, team: &TeamId, ticket: &Ticket) -> Option<Ticket> {
    let plan = ticket.plan.as_ref()?;
    if plan.attempt.is_empty() || ticket.issue.is_some() || !state.boot.cleans() || state.usage.unknown() {
        return None;
    }
    let mut matches = state.receipts.iter().filter(|r| r.ticket.plan.as_ref().is_some_and(|p| p.attempt == plan.attempt));
    let receipt = matches.next()?;
    if matches.next().is_some() || receipt.op != entry.op || receipt.project != entry.project || &receipt.team != team
        || receipt.ticket.birth.is_none() || receipt.ticket.issue.is_some() || receipt.ticket.plan != ticket.plan
        || !receipt.ticket.same_request(ticket) || (ticket.birth.is_some() && ticket.birth != receipt.ticket.birth)
    {
        return None;
    }
    Some(receipt.ticket.clone())
}

fn recovered(state: &State, entry: &Entry, team: &TeamId, ticket: &Ticket) -> Option<Ticket> {
    let receipt = receipt_of(state, entry, team, ticket)?;
    if let Some(row) = state.world.teams.get(team) {
        if row.project != entry.project || !match &row.at {
            TeamAt::Failed { ticket: saved } => saved.same_request(ticket),
            TeamAt::Attached { cwd, branch } => cwd == &ticket.path && branch.as_ref() == Some(&ticket.branch),
            _ => false,
        } {
            return None;
        }
    }
    Some(receipt)
}

fn pending_creation(state: &State, entry: &Entry, team: &TeamId, ticket: &Ticket) -> Option<Ticket> {
    let row = state.world.teams.get(team)?;
    if !matches!(row.at, TeamAt::Failed { .. }) { return None }
    let ticket = recovered(state, entry, team, ticket)?;
    let mut requested = false;
    for (index, sent) in entry.commands.iter().enumerate() {
        if sent.command.id.op != entry.op || sent.command.id.index as usize != index || sent.rejected.is_some() {
            return None;
        }
        match &sent.command.cmd {
            Cmd::AddTeam { project, team: target, place: TeamPlace::Provisioning { op, repo, path, branch, base }, .. }
                if project == &entry.project && target == team && *op == entry.op && repo.as_ref().is_none_or(|repo| repo == &ticket.repo)
                    && path == &ticket.path && branch == &ticket.branch && base == &ticket.base => requested = true,
            Cmd::RetryTeam { project, team: target } if project == &entry.project && target == team => requested = true,
            Cmd::SettleTeam { project, team: target, cwd, branch, .. } if !sent.settled && index + 1 == entry.commands.len()
                && project == &entry.project && target == team && cwd == &ticket.path && branch.as_ref() == Some(&ticket.branch) => {}
            Cmd::FailTeam { .. } | Cmd::SettleTeam { .. } | Cmd::RetryTeam { .. } | Cmd::AddTeam { .. } => return None,
            _ => {}
        }
    }
    requested.then_some(ticket)
}

/// An operation from its entry. Its restored phase asks for its work again;
/// its commands not settled are asked again under the same ids — but a
/// plan's build, which only the launch that asked for it could hold, lapsed
/// with that launch and is never asked again, nor is what a fork asked of a
/// team that is no longer its own.
fn restore(state: &mut State, entry: &Entry, journal: &[Entry], deck: &DeckFacts) -> Option<Op> {
    // A receipt names a revision in a previous deck lifetime. If the
    // loaded rows disagree, require the idempotent change again before
    // releasing owners or cleaning up. Keep all original command indices.
    let still_needed = |cmd: &Cmd| match cmd {
        Cmd::RemovePane { pane, project } => state.world.panes.get(pane).is_some_and(|p| &p.project == project),
        Cmd::RemoveTeam { team, project } => state.world.teams.get(team).is_some_and(|t| &t.project == project),
        Cmd::RemoveProject { project } => state.world.projects.contains_key(project),
        Cmd::MarkArchived { project, .. } => state.world.projects.get(project).is_some_and(|project_record| !project_record.archived),
        Cmd::SettleArchive { project, .. } => deck.projects.iter().any(|project_record| &project_record.id == project && (!project_record.archived || project_record.archiving)),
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
            // A project waiting on a Git choice still needs a successful
            // receipt for its own idempotent board and mail cleanup. Ask
            // the new launch's owners again under the original ids.
            let retry_cleanup = matches!(&entry.work,
                Work::Close { target: Target::Project, progress, .. } if !progress.failures.is_empty()
            ) && matches!(&sent.command.cmd,
                Cmd::ForgetBoards { project } | Cmd::ForgetPaneMail { project, .. } if project == &entry.project
            );
            let outcome = match (&sent.rejected, sent.settled && !repeat) {
                (Some(_), _) if retry_cleanup => None,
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
            // Older entries left the repository to the page, which took the
            // project's first folder. The ticket has the one it was made from.
            if let (Cmd::AddTeam { place: TeamPlace::Provisioning { repo, .. }, .. }, Work::Create { ticket, .. }) = (&mut cmd, &entry.work) {
                repo.get_or_insert_with(|| ticket.repo.clone());
            }
            Sent { outcome, lapsed, ..Sent::new(cmd) }
        })
        .collect();
    let book = Some(Book { written: Some(entry.clone()), ..Book::default() });
    let mut owed = false;
    let kind = match &entry.work {
        Work::Close { target, teams, panes, consent, removals, space, progress } => {
            let kind = match target {
                Target::Agent { .. } => model::Teardown::CloseAgent,
                Target::Team { .. } => model::Teardown::Disband,
                Target::Project => model::Teardown::CloseProject,
            };
            let mut teardown = Teardown::new(kind, target.clone(), teams.clone(), panes.clone(), consent.clone());
            if kind == model::Teardown::CloseProject {
                teardown.progress = progress.clone();
            }
            // A missing receipt cannot authorize deletion. For a project
            // close the same refusal as a live check leaves a choice after
            // the non-Git tail. Other operations keep their original hold.
            owed = consent.tickets.iter().any(|id| journal.iter().any(|e| e.op == *id));
            teardown.unverified.resize(removals.len(), false);
            let completed = super::teardown::plan::completed(removals, &entry.done);
            for (index, r) in removals.iter().enumerate() {
                let checkout = completed[index].checkout;
                let branches = completed[index].branches;
                if teardown.progress.keep || (checkout && branches) { continue }
                if !state.boot.cleans() || state.usage.unknown() {
                    owed = true;
                    break;
                }
                let verified = r.owner.as_ref().is_some_and(|receipt| {
                    let ticket = &receipt.ticket;
                    teams.contains(&receipt.team) && receipt.project == entry.project && ticket.repo == r.repo && ticket.path == r.path
                        && r.branches.as_slice() == std::slice::from_ref(&ticket.branch)
                        && consent.folders.iter().any(|f| !f.stays && f.repo == ticket.repo && f.path == ticket.path && f.branch.as_ref() == Some(&ticket.branch))
                        && super::queries::owner(state, teams, &ticket.path, Some(&ticket.branch)) == Some(receipt.as_ref())
                        && state.world.teams.get(&receipt.team).is_none_or(|row| row.project == entry.project
                            && matches!(&row.at, TeamAt::Attached { cwd, branch } if cwd == &ticket.path && branch.as_ref() == Some(&ticket.branch)))
                        && (checkout || !branches)
                });
                if !verified {
                    if kind == model::Teardown::CloseProject {
                        teardown.unverified[index] = true;
                    } else {
                        owed = true;
                    }
                }
            }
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
            let mut teardown = Teardown::new(model::Teardown::Archive, Target::Project, state.world.teams_of(&entry.project), panes.clone(), model::Consent::default());
            teardown.done = entry.done.clone();
            teardown.restored = true;
            teardown.phase = TearPhase::Retiring;
            teardown.waited.retire = true;
            Kind::Teardown(Box::new(teardown))
        }
        Work::Create { team, ticket } => {
            let mut create = Create::of_ticket(team.clone(), Some(ticket.clone()), false);
            create.stage = CreateStage::Settling;
            owed = create.uncertain() || !creation_saved(state, entry, team, ticket);
            if owed && !journal.iter().any(|e| matches!(&e.work, Work::Close { teams, .. } if teams.contains(team))) {
                if let Some(verified) = pending_creation(state, entry, team, ticket) {
                    // Preserve command ids, without replaying the additions.
                    if sent.last().is_some_and(|s| matches!(s.cmd, Cmd::SettleTeam { .. })) { sent.pop(); }
                    for s in &mut sent { s.lapsed = true; }
                    create.ticket = Some(verified);
                    create.stage = CreateStage::Verifying;
                    owed = false;
                }
            }
            Kind::Create(Box::new(create))
        }
        Work::MoveTeam { team, ticket, from, stop } => {
            let (change, waits) = TeamMove::restore(state, entry, team, ticket, from, *stop);
            owed = waits;
            Kind::MoveTeam(Box::new(change))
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
            // A result with a recorded issue remains outstanding.
            let shared = ticket.as_ref().is_none_or(|t| t.issue.is_none()) && team.as_ref().is_some_and(|team| {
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
                let mut create = Create::of_ticket(team.clone(), ticket.clone(), true);
                create.created = true;
                create.stage = CreateStage::Creating;
                if create.uncertain() {
                    owed = true;
                } else if journal.iter().any(|e| e.project == entry.project && matches!(&e.work,
                        Work::Close { teams, panes, .. } if teams.contains(team) || panes.contains(pane)))
                {
                    // A Close already took this fork. Its saved consent
                    // remains authoritative even if the fork's write lagged.
                    create.ticket = None;
                } else if create.undo_steps().iter().all(|step| entry.done.contains(step)) {
                    // Nothing is left to take back. The ticket stays: it
                    // names the receipt that goes with this entry.
                } else if state.world.members(team).iter().any(|member| member != pane) {
                    owed = true;
                } else if let Some(verified) = ticket.as_ref().and_then(|t| recovered(state, entry, team, t)) {
                    create.ticket = Some(verified);
                } else {
                    owed = true;
                }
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
        Work::RemoveUnheld { path, tag, repo, discard, selection, folder_id } => {
            let mut unheld = Unheld::new(path.clone(), tag.clone(), repo.clone(), *discard, selection.clone(), folder_id.clone());
            unheld.done = entry.done.clone();
            // An existing failure resumes its notice, never the destructive step.
            unheld.failed = !entry.commands.is_empty();
            owed = !unheld.complete() && !unheld.failed && (!state.boot.cleans()
                || !unheld.can_resume()
                || state.world.projects.get(&entry.project).and_then(|project_record| unheld.source(project_record)).is_none());
            unheld.answered = true;
            Kind::RemoveUnheld(unheld)
        }
    };
    owed |= state.usage.holds(entry);
    if owed || matches!(&kind, Kind::MoveTeam(_)) || matches!(&kind, Kind::Create(c) if c.stage == CreateStage::Settling) {
        // A saved creation needs no replay, and a move asks the deck anew. An unresolved operation
        // keeps its original commands in the book only.
        sent.clear();
    }
    Some(Op { project: entry.project.clone(), ask: None, book, sent, kind, owed })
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
    owed.run(Effect::Clean { op: id, attempt: 0, slot: None, step: Step::Stores, how: Clean::Retain { projects: reconcile.projects.clone() } })
}
