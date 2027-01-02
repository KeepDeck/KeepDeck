/**
 * Minimizing a member of a team — the one rule of whether it may be, and
 * the one way it is, whoever asks (its header's control, its header's
 * menu, View ▸ Minimize Agent): never the last on its grid, which would
 * leave the grid empty. A member on loan to the maximize is minimized by
 * its loan ending: back on the shelf for the reasons it kept. Bringing one
 * back is not here: it is a "back" (`unhideOn`).
 */
import { findPane, findProject } from "../../domain/deck";
import type { FrameAsk } from "../../ipc/generated/arrangement/FrameAsk";
import type { Pressed } from "../../ipc/generated/arrangement/Pressed";
import { aloneOnGrid, teamAsk } from "./frameKey";
import { onLoan } from "./onStage";
import { flipSpotlightOn, type SpotlightSteps } from "./unhide";

/** Why a member may not be minimized: it is the last on its grid. */
export type MinimizeRefusal = { kind: "lastVisible" };

/**
 * Whether a member of the team `ask` frames may be minimized — null — or
 * why not: only while more than one member is on the grid — minimizing the
 * last would leave the grid empty. A maximized member is one tile, but the
 * others stay on the grid behind it, so it may still be minimized.
 */
export function minimizeRefusal(ask: FrameAsk): MinimizeRefusal | null {
  return aloneOnGrid(ask) ? { kind: "lastVisible" } : null;
}

/** The view a minimize of `panes` would make of the team `ask` frames: the
 * same ask, `panes` off the grid with those hidden already. The page asks
 * its frame to show what a minimize leaves before it is made. */
export function minimizedAsk(ask: FrameAsk, panes: readonly string[]): FrameAsk {
  const hidden = [...ask.view.hidden, ...panes.filter((pane) => !ask.view.hidden.includes(pane))];
  return { ...ask, view: { ...ask.view, hidden } };
}

/** The sides a release of the gesture `pressed` rides may minimize, each a
 * frame of what it leaves (`minimizedAsk`) the gesture's picture shows, in
 * the order the picture keeps those frames: a divider's side before it,
 * then after it; a corner's, the side of each entry of its `past`, in
 * turn. */
export function afterSides(pressed: Pressed): readonly (readonly string[])[] {
  switch (pressed.kind) {
    case "divider":
      return [pressed.before.side, pressed.after.side];
    case "corner":
      return pressed.past.map((past) => past.side);
  }
}

/** The steps a minimize takes, over the deck they are taken on: the
 * minimize, and the spotlight a loan ends by. */
export interface MinimizeSteps extends SpotlightSteps {
  minimize(projectId: string, paneId: string): void;
}

/** Minimize `paneId`, step by step over `steps`: refused while it is the
 * last on its grid (`minimizeRefusal` over its team's `teamAsk`); nothing
 * for a pane off the grid already, or one the deck does not have; one on
 * loan to the maximize (`onLoan`) back on the shelf for the reasons it
 * kept, the maximize ended (`flipSpotlightOn`); else minimized. The
 * refusal, or null. */
export function minimizeOn(steps: MinimizeSteps, projectId: string, paneId: string): MinimizeRefusal | null {
  const { projects, viewByProject } = steps.getSnapshot();
  const project = findProject(projects, projectId);
  const pane = findPane(projects, projectId, paneId);
  if (project === undefined || pane === undefined) return null;
  const ask = teamAsk(project, viewByProject[projectId], pane.team.teamId);
  if (ask.view.hidden.includes(paneId)) return null;
  const refusal = minimizeRefusal(ask);
  if (refusal !== null) return refusal;
  if (onLoan(viewByProject[projectId], paneId)) flipSpotlightOn(steps, projectId, paneId);
  else steps.minimize(projectId, paneId);
  return null;
}
