import type { PaneInputFocusPort } from "./paneInputFocusController";
import { findPane, findWorkspace, spotlightOn, type DeckState } from "../domain/deck";
import type { ShapeAsk, ShapeResult } from "./stage/afterShape";
import { maximizedOn, unhideOn, type UnhideSteps } from "./stage/unhide";

/** The steps a pane is brought into view by, over the deck they are taken
 * on: its team opened, each reason it is hidden taken off, the spotlight
 * moved onto it. */
export interface RevealSteps extends Pick<UnhideSteps, "getSnapshot" | "unminimize" | "unsuspend" | "spotlight"> {
  open(workspaceId: string, teamId: string): void;
}

/** Bring an addressed pane into view, step by step over `steps`: the policy
 * of a reveal — an agent's ask — whoever writes it. */
export function revealOn(steps: RevealSteps & UnhideSteps, workspaceId: string, paneId: string): void {
  // The pane's team first: a pane is only ever in front of the person
  // inside its own team, so the level moves before any marker comes
  // off — the restore below highlights the pane, and a highlight has
  // to land on the slice that is then in view.
  const team = findPane(steps.getSnapshot().workspaces, workspaceId, paneId)?.team;
  if (team) steps.open(workspaceId, team.teamId);

  unhideOn(steps, workspaceId, paneId, "take");

  // Read again: bringing the pane back (`unhideOn`) ends its grid's
  // maximize, and a spotlight decided from the earlier snapshot would bring
  // back a focus that was meant to go.
  const now = steps.getSnapshot();
  const ws = findWorkspace(now.workspaces, workspaceId);
  const maximized = ws ? spotlightOn(ws, now.viewByWs[workspaceId]?.focus, paneId) : null;
  if (maximized && maximized !== paneId) {
    // Preserve fullscreen semantics by switching its spotlight to the
    // addressed pane instead of silently dropping back to the grid.
    steps.spotlight(workspaceId, paneId);
  }
}

/**
 * Show a pane to the person, changing as little as possible, step by step
 * over `steps`: its team opened, every reason it is hidden taken off — and,
 * when a maximize is up on its grid as the stage shows it, the pane comes
 * into the maximize; else it stands in its place. The policy of the
 * person's "show", whoever writes it.
 */
export function showOn(steps: RevealSteps & UnhideSteps, workspaceId: string, paneId: string): void {
  const pane = findPane(steps.getSnapshot().workspaces, workspaceId, paneId);
  if (!pane) return;
  // The team first, as a reveal opens it: the restore below highlights the
  // pane, and a highlight has to land on the slice that is then in view.
  steps.open(workspaceId, pane.team.teamId);
  // Read BEFORE any reason comes off: bringing the pane back (`unhideOn`)
  // ends its grid's maximize, and the person's maximize is what the pane
  // comes into.
  const up = maximizedOn(steps.getSnapshot(), workspaceId, pane.team.teamId);
  unhideOn(steps, workspaceId, paneId, "take");
  if (up !== null && up !== paneId) steps.spotlight(workspaceId, paneId);
}

/** How a write of the stage ended: done, or failed or gone — nothing
 * written. */
export type StageStep = { kind: "done" } | { kind: "failed" } | { kind: "gone" };

/** The stage's writer, as the view's actions need it. */
export interface PaneViewStagePort {
  /** Maximize a pane on its team's grid, or bring the grid back. */
  flipMaximized(workspaceId: string, paneId: string): Promise<StageStep>;
  /** Ask a team's arrangement an item of its shape, and write the view
   * after its outcome. */
  shape(workspaceId: string, team: string, ask: ShapeAsk): Promise<ShapeResult>;
}

export interface PaneViewActions {
  toggleMaximize(workspaceId: string, paneId: string): Promise<void>;
  /** An item of `team`'s shape chosen in a ⋯ (`ask`): the shape asked and
   * the view written after it — then the keyboard back to the pane
   * selected on the workspace. */
  shapeTeam(workspaceId: string, team: string, ask: ShapeAsk): Promise<void>;
}

/** Go on with `then` once the stage's write is done: a step the stage did
 * not write — its frames failed, or the runtime is gone — goes no further. */
async function onceWritten(step: Promise<StageStep>, then: () => void): Promise<void> {
  if ((await step).kind === "done") then();
}

/** Presentation policy shared by the pane's chrome and the menu hotkey. */
export function createPaneViewActions(
  stage: PaneViewStagePort,
  paneInputFocus: PaneInputFocusPort,
  deck: { getSnapshot(): DeckState },
): PaneViewActions {
  return {
    async toggleMaximize(workspaceId, paneId) {
      // The chrome button receives browser focus before its click. Selection
      // may already be unchanged, so an explicit request must follow layout
      // — once it is written: a maximize the stage did not write asks for
      // nothing.
      await onceWritten(stage.flipMaximized(workspaceId, paneId), () => paneInputFocus.requestFocus(paneId));
    },
    async shapeTeam(workspaceId, team, ask) {
      // The ⋯ takes browser focus back to its button as its item runs, and
      // the pane selected is most often the same one: an explicit request
      // must follow the write — once it is done; a shape the stage did not
      // write asks for nothing. Read after the write: a card's item opens
      // the team, and the selection it lands on is the one to type to. The
      // keyboard goes only where it may: a pane out of view, or under a
      // dialog, takes nothing.
      if ((await stage.shape(workspaceId, team, ask)).kind !== "done") return;
      const select = deck.getSnapshot().viewByWs[workspaceId]?.select;
      if (select) paneInputFocus.requestFocus(select);
    },
  };
}

/** The stage's writer, as bringing a team or a pane in front of the person
 * needs it. */
export interface PaneActivationStagePort {
  /** Open a team on its workspace's stage. */
  enterTeam(workspaceId: string, teamId: string): Promise<StageStep>;
  /** Show a pane to the person on its workspace's stage (`showOn`), as one
   * write. */
  show(workspaceId: string, paneId: string): Promise<StageStep>;
  /** Bring a pane into view on its workspace's stage for an agent's ask
   * (`revealOn`), as one write. */
  reveal(workspaceId: string, paneId: string): Promise<StageStep>;
}

/** What is in front of the person: the workspace on screen, and the pane
 * selected on it. */
export interface PaneSelectionPort {
  selectWorkspace(workspaceId: string): void;
  selectPane(workspaceId: string, paneId: string): void;
}

export interface PaneActivation {
  /** Put the person inside a team: the team open on its workspace's stage,
   * then the workspace on screen — once the team is written open, so no
   * frame shows another on the way through. A team the stage did not open
   * brings nothing forward. */
  activateTeam(workspaceId: string, teamId: string): Promise<void>;
  /** Show one agent to the person, on the paths a person takes to it — a
   * tray chip, a notification, needs-you, statistics, Start fresh once
   * answered, the voice's agent.focus and pane.write focusInput: the pane
   * shown on its workspace's stage (`showOn`), then the workspace on screen
   * and the pane selected and taking the keyboard — once the show is
   * written, so the workspace comes forward with the pane already in view,
   * and no frame shows it at its earlier level on the way through. A show
   * the stage did not write goes no further. */
  showPane(workspaceId: string, paneId: string): Promise<void>;
  /** Bring one agent in front of the person for an agent's tool
   * (agent.focus, pane.write focusInput called from an agent's pane): as
   * `showPane`, the pane revealed on its stage (`revealOn`) rather than
   * shown. */
  revealPane(workspaceId: string, paneId: string): Promise<void>;
}

/** The order a team or a pane is brought in front of the person in — each
 * step after the stage's write only once that write is done: the policy of
 * a navigation, whoever asks for it (a notification, a command, a card). */
export function createPaneActivation(
  stage: PaneActivationStagePort,
  selection: PaneSelectionPort,
  paneInputFocus: PaneInputFocusPort,
): PaneActivation {
  /** The pane, once `written`, in front of the person: its workspace on
   * screen, the pane selected and taking the keyboard. */
  const inFront = (written: Promise<StageStep>, workspaceId: string, paneId: string) =>
    onceWritten(written, () => {
      selection.selectWorkspace(workspaceId);
      selection.selectPane(workspaceId, paneId);
      paneInputFocus.requestFocus(paneId);
    });
  return {
    async activateTeam(workspaceId, teamId) {
      await onceWritten(stage.enterTeam(workspaceId, teamId), () => selection.selectWorkspace(workspaceId));
    },
    showPane: (workspaceId, paneId) => inFront(stage.show(workspaceId, paneId), workspaceId, paneId),
    revealPane: (workspaceId, paneId) => inFront(stage.reveal(workspaceId, paneId), workspaceId, paneId),
  };
}
