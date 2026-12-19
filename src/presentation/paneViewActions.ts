import type { PaneInputFocusPort } from "./paneInputFocusController";
import { findPane, findWorkspace, stagePanes, type DeckState } from "../domain/deck";
import type { ShapeAsk, ShapeResult } from "./stage/afterShape";
import { onLoan, resolveSelectedPaneId } from "./stage/onStage";
import { flipSpotlightOn, maximizedOn, settleLoneLoanOn, unhideOn, type UnhideSteps } from "./stage/unhide";

/** The steps a pane is brought into view by, over the deck they are taken
 * on: its team opened, each reason it is hidden taken off, the spotlight
 * moved onto it. */
export interface RevealSteps extends Pick<UnhideSteps, "getSnapshot" | "unminimize" | "unsuspend" | "spotlight"> {
  open(workspaceId: string, teamId: string): void;
}

/** Whether `paneId` is in front of the person already, on loan to its
 * grid's maximize (`onLoan`), once its team is open: a show and a reveal
 * alike leave it as it is — no reason taken off, no maximize ended — and
 * only the selection the bringing ends with is theirs. */
function inFrontOnLoan(steps: Pick<RevealSteps, "getSnapshot">, workspaceId: string, paneId: string): boolean {
  return onLoan(steps.getSnapshot().viewByWs[workspaceId], paneId);
}

/** Bring an addressed pane into view, step by step over `steps`: the policy
 * of a reveal — an agent's ask — whoever writes it. */
export function revealOn(steps: RevealSteps & UnhideSteps, workspaceId: string, paneId: string): void {
  // The pane's team first: a pane is only ever in front of the person
  // inside its own team, so the level moves before any marker comes
  // off — the restore below highlights the pane, and a highlight has
  // to land on the slice that is then in view.
  const team = findPane(steps.getSnapshot().workspaces, workspaceId, paneId)?.team;
  if (team) {
    steps.open(workspaceId, team.teamId);
    // A loan its grid shows no maximize for kept first: what the reveal
    // brings stands beside it, not under a maximize the person never saw.
    settleLoneLoanOn(steps, workspaceId, team.teamId);
  }
  if (inFrontOnLoan(steps, workspaceId, paneId)) return;

  unhideOn(steps, workspaceId, paneId, "take");

  // Read again: bringing the pane back (`unhideOn`) ends its grid's
  // maximize, and a spotlight decided from the earlier snapshot would bring
  // back a focus that was meant to go.
  const maximized = team ? maximizedOn(steps.getSnapshot(), workspaceId, team.teamId) : null;
  if (maximized && maximized !== paneId) {
    // Preserve fullscreen semantics by switching its spotlight to the
    // addressed pane instead of silently dropping back to the grid.
    flipSpotlightOn(steps, workspaceId, paneId);
  }
}

/**
 * Show a pane to the person, changing as little as possible, step by step
 * over `steps`: its team opened — and, when a maximize is up on its grid as
 * the stage shows it, the pane comes into the maximize as it is: one a
 * reason hides comes on loan to it (`onLoan`), keeping the reason, so it
 * goes back to the shelf when the maximize ends. Else every reason it is
 * hidden is taken off, and it stands in its place — beside a member on loan
 * standing alone on its grid, whose maximize the stage did not show: that
 * loan is kept first (`settleLoneLoanOn`). One on loan already is left as
 * it is. The policy of the person's "show", whoever writes it.
 */
export function showOn(steps: RevealSteps & UnhideSteps, workspaceId: string, paneId: string): void {
  const pane = findPane(steps.getSnapshot().workspaces, workspaceId, paneId);
  if (!pane) return;
  // The team first, as a reveal opens it: the restore below highlights the
  // pane, and a highlight has to land on the slice that is then in view.
  steps.open(workspaceId, pane.team.teamId);
  settleLoneLoanOn(steps, workspaceId, pane.team.teamId);
  if (inFrontOnLoan(steps, workspaceId, paneId)) return;
  const up = maximizedOn(steps.getSnapshot(), workspaceId, pane.team.teamId);
  if (up !== null && up !== paneId) {
    flipSpotlightOn(steps, workspaceId, paneId);
    return;
  }
  unhideOn(steps, workspaceId, paneId, "take");
}

/** A pane brought in front of the person by `bring` — `showOn` for the
 * person's show, `revealOn` for an agent's — step by step over `steps`: its
 * workspace on screen, the pane brought, then selected last, over the
 * selection opening its team settles, so it holds the keyboard once its
 * terminal has an input. */
export function inFrontOn(
  steps: RevealSteps & UnhideSteps & PaneSelectionPort,
  workspaceId: string,
  paneId: string,
  bring: (steps: RevealSteps & UnhideSteps, workspaceId: string, paneId: string) => void,
): void {
  steps.selectWorkspace(workspaceId);
  bring(steps, workspaceId, paneId);
  steps.selectPane(workspaceId, paneId);
}

/** How a write of the stage ended: done, or failed or gone — nothing
 * written. */
export type StageStep = { kind: "done" } | { kind: "failed" } | { kind: "gone" };

/** The stage's writer, as the view's actions need it. */
export interface PaneViewStagePort {
  /** Maximize a pane on its team's grid, or bring the grid back. */
  flipMaximized(workspaceId: string, paneId: string): Promise<StageStep>;
  /** Keep a member on loan to its grid's maximize on the stage. */
  keep(workspaceId: string, paneId: string): Promise<StageStep>;
  /** Ask a team's arrangement an item of its shape, and write the view
   * after its outcome. */
  shape(workspaceId: string, team: string, ask: ShapeAsk): Promise<ShapeResult>;
}

export interface PaneViewActions {
  toggleMaximize(workspaceId: string, paneId: string): Promise<void>;
  /** Keep on the stage, from the header of a pane on loan to the
   * maximize: its reasons off, then the keyboard back to it — its button
   * took it. */
  keep(workspaceId: string, paneId: string): Promise<void>;
  /** An item of `team`'s shape chosen in a ⋯ (`ask`): the keyboard back to
   * the pane selected on the workspace, then the shape asked and the view
   * written after it. */
  shapeTeam(workspaceId: string, team: string, ask: ShapeAsk): Promise<void>;
}

/** Go on with `then` once the stage's write is done: a step the stage did
 * not write — its frames failed, or the runtime is gone — goes no further.
 * Whether it was done. */
async function onceWritten(step: Promise<StageStep>, then: () => void): Promise<boolean> {
  const done = (await step).kind === "done";
  if (done) then();
  return done;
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
    async keep(workspaceId, paneId) {
      // As the maximize's own button: the click took browser focus, and the
      // selection does not change for the pane to take it back by itself.
      await onceWritten(stage.keep(workspaceId, paneId), () => paneInputFocus.requestFocus(paneId));
    },
    async shapeTeam(workspaceId, team, ask) {
      // The ⋯ takes browser focus back to its button as its item runs, and
      // the pane selected stays the same: an explicit request gives the
      // keyboard back — as the item is chosen, not once its answer comes,
      // by when the person may be typing somewhere else. At the cards level
      // nothing is selected: the team a card opens gives its pane the
      // keyboard as it comes into view. The keyboard goes only where it
      // may: a pane out of view, or under a dialog, takes nothing.
      const { workspaces, viewByWs } = deck.getSnapshot();
      const ws = findWorkspace(workspaces, workspaceId);
      const view = viewByWs[workspaceId];
      const select = ws && resolveSelectedPaneId(stagePanes(ws, view), view);
      if (select) paneInputFocus.requestFocus(select);
      // Focus enlarges the same pane that gets the keyboard. A team card
      // has no selection of its own, so it leaves the target to the layout.
      const request = ask.asker === "crumb" && ask.intent.kind === "leadOthers" && select
        ? { ...ask, intent: { ...ask.intent, selected: select } }
        : ask;
      await stage.shape(workspaceId, team, request);
    },
  };
}

/** The stage's writer, as bringing a team or a pane in front of the person
 * needs it. */
export interface PaneActivationStagePort {
  /** Open a team on its workspace's stage. */
  enterTeam(workspaceId: string, teamId: string): Promise<StageStep>;
  /** Show a pane to the person (`inFrontOn` with `showOn`): its workspace
   * on screen, the pane shown on its stage and selected — as one write. */
  show(workspaceId: string, paneId: string): Promise<StageStep>;
  /** Bring a pane into view for an agent's ask (`inFrontOn` with
   * `revealOn`): its workspace on screen, the pane revealed on its stage and
   * selected — as one write. */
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
   * answered, the voice's agent.focus and pane.write focusInput: its
   * workspace on screen, the pane shown on its stage and selected, as one
   * write of the stage's (`show`) — so the workspace comes forward with the
   * pane already in view, and no frame shows it at its earlier level on the
   * way through — then, once written, the pane taking the keyboard. A show
   * the stage did not write goes no further. Whether the pane came in front
   * of the person. */
  showPane(workspaceId: string, paneId: string): Promise<boolean>;
  /** Bring one agent in front of the person for an agent's tool
   * (agent.focus, pane.write focusInput called from an agent's pane): as
   * `showPane`, the pane revealed on its stage (`reveal`) rather than
   * shown. */
  revealPane(workspaceId: string, paneId: string): Promise<boolean>;
}

/** The order a team or a pane is brought in front of the person in — each
 * step after the stage's write only once that write is done: the policy of
 * a navigation, whoever asks for it (a notification, a command, a card). */
export function createPaneActivation(
  stage: PaneActivationStagePort,
  /** The workspace on screen, for a team: a pane's is put there by the
   * stage's write that brings it (`inFrontOn`). */
  selection: Pick<PaneSelectionPort, "selectWorkspace">,
  paneInputFocus: PaneInputFocusPort,
): PaneActivation {
  /** The pane, once `written` in front of the person — its workspace on
   * screen and the pane selected, by the write itself — taking the
   * keyboard. Whether it was written. */
  const inFront = (written: Promise<StageStep>, paneId: string) =>
    onceWritten(written, () => paneInputFocus.requestFocus(paneId));
  return {
    async activateTeam(workspaceId, teamId) {
      await onceWritten(stage.enterTeam(workspaceId, teamId), () => selection.selectWorkspace(workspaceId));
    },
    showPane: (workspaceId, paneId) => inFront(stage.show(workspaceId, paneId), paneId),
    revealPane: (workspaceId, paneId) => inFront(stage.reveal(workspaceId, paneId), paneId),
  };
}
