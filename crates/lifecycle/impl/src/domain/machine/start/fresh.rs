//! A missing folder blocks the old conversation. An explicit fresh start
//! takes only the current location of the same team, keeping the seat.
use super::{bound, fresh, launch_owner, moving, owns_target, target_of, Debt, Hold, Slot, Stage, StartRow};
use crate::domain::command::{Cmd, FreshStart, Outcome, ProbeResult, StartResult};
use crate::domain::ids::{AskId, OpId, PaneId};
use crate::domain::machine::{answer_op, finish, launch, Fx, Kind, Op, State};
use crate::domain::model::{Answer, Minted, Refusal, RunId, StartIdle, WakeOrigin};
use crate::domain::world::TeamAt;

fn change_for(state: &State, pane: PaneId, run: Option<RunId>) -> Result<FreshStart, Refusal> {
    let facts = state.starts.facts.as_ref().ok_or(Refusal::Busy)?;
    let fact = facts.panes.get(&pane).ok_or(Refusal::NotFound)?;
    let row = state.starts.rows.get(&pane).ok_or(Refusal::Changed)?;
    let Stage::Held { cause: Hold::MissingDir { dir } } = &row.stage else {
        return Err(Refusal::Changed);
    };
    let target = row.target.as_ref().ok_or(Refusal::Changed)?;
    if Some(row.run) != run || !owns_target(state, target, row, fact) || fact.cwd.as_ref() != Some(dir) {
        return Err(Refusal::Changed);
    }
    if state.facts_page != state.page
        || state.sessions_down
        || row.step.is_some()
        || row.ahead_of(facts, pane)
        || moving(state, pane)
        || fact.slot != Slot::Empty
        || launch::pane_busy(state, &launch_owner(pane, fact))
        || matches!(fact.idle, StartIdle::Waking { .. })
    {
        return Err(Refusal::Busy);
    }
    if !fact.available {
        return Err(Refusal::AgentUnavailable);
    }
    if fact.bound && fact.conversation.is_none()
        || fact.conversation.as_ref().is_some_and(|key| state.usage.uncertain(&fact.workspace, &key.session))
    {
        return Err(Refusal::JournalUnavailable);
    }
    let TeamAt::Attached { cwd, branch } = &state.world.teams[&fact.team].at else {
        return Err(Refusal::Provisioning);
    };
    Ok(FreshStart {
        target: target.clone(),
        team: fact.team.clone(),
        assignment_uuid: fact.assignment_uuid.clone(),
        expected: fact.idle.clone(),
        conversation: fact.conversation.clone(),
        from: dir.clone(),
        cwd: cwd.clone(),
        branch: branch.clone(),
    })
}

pub(in crate::domain::machine) fn begin_fresh(
    state: &mut State,
    ask: AskId,
    pane: PaneId,
    run: Option<RunId>,
) -> Result<(), Refusal> {
    let change = change_for(state, pane, run)?;
    let probe = Cmd::ProbeDir { target: change.target.clone(), dir: change.cwd.clone() };
    let mut op = Op::new(change.target.workspace.clone(), ask, false, Kind::Fresh(Box::new(change)));
    op.send(probe);
    let id = state.mint_op();
    state.ops.insert(id, op);
    Ok(())
}

pub(in crate::domain::machine) fn advance_fresh(state: &mut State, id: OpId, fx: &mut Fx) {
    let op = &state.ops[&id];
    let Kind::Fresh(change) = &op.kind else {
        return;
    };
    let pane = change.target.pane;
    let Some(sent) = op.sent.last() else { return };
    let Some(outcome) = &sent.outcome else { return };
    let answer = match (&sent.cmd, outcome) {
        (Cmd::ProbeDir { .. }, Outcome::Start { result: StartResult::Probed { result } }) => {
            if *result != ProbeResult::Present {
                Answer::refused(Refusal::Provisioning)
            } else if change_for(state, pane, Some(change.target.run)).as_ref() != Ok(change) {
                Answer::refused(Refusal::Changed)
            } else {
                let cmd = Cmd::BeginFresh { change: change.clone() };
                state.ops.get_mut(&id).expect("fresh").send(cmd);
                return;
            }
        }
        (Cmd::BeginFresh { .. }, Outcome::Applied { revision: Some(revision) } | Outcome::Unchanged { revision: Some(revision) }) => {
            // The deck answer, its persisted revision and the page's view
            // of that revision can arrive in any order.
            let Some(facts) = &state.starts.facts else {
                return;
            };
            if !sent.settled(state.saved) || state.facts_page != state.page || facts.deck_rev < *revision {
                return;
            }
            let fact = facts.panes.get(&pane).filter(|fact| {
                fact.workspace == change.target.workspace
                    && fact.instance == change.target.instance
                    && fact.team == change.team
                    && fact.assignment_uuid == change.assignment_uuid
                    && fact.cwd.as_ref() == Some(&change.cwd)
                    && !bound(fact)
                    && fact.slot == Slot::Empty
                    && matches!(fact.idle, StartIdle::Ready | StartIdle::Waking { origin: WakeOrigin::Manual, .. })
            });
            if let (Some(fact), Some(owner)) = (fact, state.world.panes.get_mut(&pane)) {
                owner.start = Some(change.cwd.clone());
                owner.suspended = false;
                let run = RunId(id);
                let mut row = StartRow::new(run, Some(Debt::StartAgain));
                row.target = Some(target_of(fact, pane, run));
                row.stage = Stage::Build { mode: fresh(fact) };
                state.starts.rows.insert(pane, row);
                Answer::Accepted { op: id, minted: Minted::default() }
            } else {
                Answer::refused(Refusal::Changed)
            }
        }
        (_, Outcome::Rejected { why }) => Answer::refused(Refusal::Rejected { why: why.clone() }),
        _ => Answer::refused(Refusal::Changed),
    };
    answer_op(state.ops.get_mut(&id).expect("fresh"), fx, answer);
    finish(state, id);
}
