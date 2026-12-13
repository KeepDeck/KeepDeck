/**
 * The stage's writer: the actions of the view that move a frame's key — a
 * team entered or left, a pane minimized, maximized, woken, shown to the
 * person or revealed for an agent — written through the deck's one queue of
 * writes (deckWrites), each only once the frame of the deck it makes is in.
 * The deck's other writer is the owner of the lifecycle's commands
 * (lifecycle/deckCommands): between the two, every write that moves a
 * frame's key.
 *
 * Each action is one write of the queue. One the frames' fault kept back
 * wrote nothing: the view stays as it was, and the action answers failed,
 * the fault's code logged and said in the hint channel. One the runtime
 * outlived wrote nothing either, and answers gone, saying nothing.
 *
 * An item of a team's shape — the ⋯'s Even grid, lead + others, Undo — is
 * the arrangement's to decide: asked of its machine first, and only an
 * outcome it did not refuse writes the view after it (`afterShapeOn`). That
 * write renews the team at the state the outcome was answered in, so the
 * frame of the new shape is in before the view is written — and before the
 * action is answered even when the view stays as it was. Once it ended, the
 * hint its end shows (`hintOfShape`) — the plaque with its Undo, the
 * machine's refusal, no answer — goes up in the hint channel, after the
 * write. The plaque's Undo takes the plaque down at once, and is such an
 * item of its team's.
 */
import type { arrangementAsk, FrameFault } from "../ipc/arrangement";
import { log } from "../ipc/log";
import { hintOfShape, PLAQUE_UNDO, type Plaque } from "../presentation/hints";
import { revealOn, showOn, type PaneSelectionPort, type RevealSteps } from "../presentation/paneViewActions";
import { afterShapeOn, type ShapeAsk, type ShapeResult } from "../presentation/stage/afterShape";
import type { DeckDraft, DeckWrites } from "./deckWrites";
import type { HintChannel } from "./hintChannel";
import { logFrameFault, type Renew } from "./stageFrames";

/** How an action of the stage ended: written, or kept back by the frames'
 * fault, or outlived by the runtime — nothing written. */
export type StageOutcome = { kind: "done" } | { kind: "failed"; fault: FrameFault } | { kind: "gone" };

export interface StageActions {
  /** Open `team` on the workspace's stage. */
  enterTeam(workspaceId: string, team: string): Promise<StageOutcome>;
  /** Back from the open team to the workspace's team cards. */
  leaveTeam(workspaceId: string): Promise<StageOutcome>;
  /** Minimize a pane, or bring a minimized one back. */
  flipMinimized(workspaceId: string, paneId: string): Promise<StageOutcome>;
  /** Maximize a pane on its team's grid, or bring the grid back. */
  flipMaximized(workspaceId: string, paneId: string): Promise<StageOutcome>;
  /** Ask panes to wake. */
  wakePanes(workspaceId: string, paneIds: readonly string[]): Promise<StageOutcome>;
  /** Show a pane to the person (`showOn`) — its team open, every reason it
   * is hidden off, in the maximize when one is up on its grid — as one
   * write. */
  show(workspaceId: string, paneId: string): Promise<StageOutcome>;
  /** Bring a pane into view for an agent's ask (`revealOn`) — its team
   * open, every reason it is hidden off, the spotlight on it when one is
   * up — as one write. */
  reveal(workspaceId: string, paneId: string): Promise<StageOutcome>;
  /** Ask `team`'s arrangement what an item of its shape asks — its intent,
   * from where it was chosen — and write the view after the outcome, once
   * the frame of the shape it made is in; then show the hint its end
   * shows. */
  shape(workspaceId: string, team: string, ask: ShapeAsk): Promise<ShapeResult>;
  /** The plaque's Undo: the plaque down at once, then its team's change
   * taken back as an item of its shape asks it (`PLAQUE_UNDO`). */
  undoPlaque(plaque: Plaque): Promise<ShapeResult>;
}

/** The steps a show, a reveal and a landing take, each its transition on
 * `draft` — the one adapter, for both of the deck's writers. */
export function stageSteps(draft: DeckDraft): RevealSteps & PaneSelectionPort {
  return {
    getSnapshot: draft.getSnapshot,
    open: draft.openTeam,
    unminimize: draft.toggleMinimize,
    unsuspend: draft.restoreSuspendedPane,
    spotlight: draft.toggleFocus,
    selectWorkspace: draft.selectWorkspace,
    selectPane: draft.selectPane,
  };
}

const DONE: StageOutcome = { kind: "done" };

export function createStageActions(
  writes: DeckWrites,
  hints: Pick<HintChannel, "show" | "dismiss">,
  /** The arrangement's door a team's shape is asked through. */
  arrangement: { ask: typeof arrangementAsk },
): StageActions {
  /** One write of the queue, planned by `plan` on its draft — with
   * `renew`, once the frames of the renewed team are of its state; the
   * frames' fault logged. */
  async function wrote(plan: (draft: DeckDraft) => void, renew?: Renew): Promise<StageOutcome> {
    const done = await writes.write(plan, renew);
    if (done.kind === "written") return DONE;
    if (done.kind === "gone") return done;
    logFrameFault("the stage wrote nothing", done.fault);
    return { kind: "failed", fault: done.fault };
  }

  /** One write of the queue (`wrote`), the frames' fault said in the hint
   * channel. */
  async function written(plan: (draft: DeckDraft) => void): Promise<StageOutcome> {
    const outcome = await wrote(plan);
    if (outcome.kind === "failed") hints.show({ kind: "stageFailed", fault: outcome.fault });
    return outcome;
  }

  /** `team`'s arrangement asked `intent`, and the view after its outcome
   * written as one write — with the team renewed at the state the outcome
   * was answered in. */
  async function shaped(workspaceId: string, team: string, { intent, asker }: ShapeAsk): Promise<ShapeResult> {
    const answer = await arrangement.ask(team, intent);
    if (answer.kind === "fault") {
      log.warn("web:stage", `the layout's ask got no answer: ${intent.kind} of ${team}: ${answer.fault.error}`);
      return { kind: "unanswered" };
    }
    const { rev, outcome } = answer.answered;
    if (outcome.kind === "refused") return { kind: "refused", refusal: outcome.refusal };
    const view = await wrote((draft) => afterShapeOn(stageSteps(draft), workspaceId, team, outcome, asker), { team, rev });
    switch (view.kind) {
      case "done":
        return { kind: "done", outcome };
      case "failed":
        return { kind: "failed", fault: view.fault, outcome };
      case "gone":
        return view;
    }
  }

  /** `team`'s shape asked `ask`, the view written after it, and the hint
   * its end shows shown. */
  async function shape(workspaceId: string, team: string, ask: ShapeAsk): Promise<ShapeResult> {
    const result = await shaped(workspaceId, team, ask);
    const hint = hintOfShape(workspaceId, team, result);
    if (hint !== null) hints.show(hint);
    return result;
  }

  return {
    enterTeam: (workspaceId, team) => written((draft) => draft.openTeam(workspaceId, team)),
    leaveTeam: (workspaceId) => written((draft) => draft.closeTeam(workspaceId)),
    flipMinimized: (workspaceId, paneId) => written((draft) => draft.toggleMinimize(workspaceId, paneId)),
    flipMaximized: (workspaceId, paneId) => written((draft) => draft.toggleFocus(workspaceId, paneId)),
    wakePanes: (workspaceId, paneIds) => written((draft) => draft.requestPanesWake(workspaceId, paneIds)),
    show: (workspaceId, paneId) => written((draft) => showOn(stageSteps(draft), workspaceId, paneId)),
    reveal: (workspaceId, paneId) => written((draft) => revealOn(stageSteps(draft), workspaceId, paneId)),
    shape,
    undoPlaque(plaque) {
      hints.dismiss(plaque);
      return shape(plaque.workspaceId, plaque.team, PLAQUE_UNDO);
    },
  };
}
