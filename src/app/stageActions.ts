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
 */
import type { FrameFault } from "../ipc/arrangement";
import { revealOn, showOn, type PaneSelectionPort, type RevealSteps } from "../presentation/paneViewActions";
import type { DeckDraft, DeckWrites } from "./deckWrites";
import type { HintChannel } from "./hintChannel";
import { logFrameFault } from "./stageFrames";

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

export function createStageActions(writes: DeckWrites, hints: Pick<HintChannel, "show">): StageActions {
  /** One write of the queue, planned by `plan` on its draft. */
  async function written(plan: (draft: DeckDraft) => void): Promise<StageOutcome> {
    const done = await writes.write(plan);
    if (done.kind === "written") return DONE;
    if (done.kind === "gone") return done;
    logFrameFault("the stage wrote nothing", done.fault);
    hints.show({ kind: "stageFailed", fault: done.fault });
    return { kind: "failed", fault: done.fault };
  }

  return {
    enterTeam: (workspaceId, team) => written((draft) => draft.openTeam(workspaceId, team)),
    leaveTeam: (workspaceId) => written((draft) => draft.closeTeam(workspaceId)),
    flipMinimized: (workspaceId, paneId) => written((draft) => draft.toggleMinimize(workspaceId, paneId)),
    flipMaximized: (workspaceId, paneId) => written((draft) => draft.toggleFocus(workspaceId, paneId)),
    wakePanes: (workspaceId, paneIds) => written((draft) => draft.requestPanesWake(workspaceId, paneIds)),
    show: (workspaceId, paneId) => written((draft) => showOn(stageSteps(draft), workspaceId, paneId)),
    reveal: (workspaceId, paneId) => written((draft) => revealOn(stageSteps(draft), workspaceId, paneId)),
  };
}
