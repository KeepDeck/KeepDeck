/**
 * Minimizing a member of a team — the one rule of whether it may be, and
 * the one way it is, whoever asks (its header's control, its header's
 * menu, View ▸ Minimize Agent): never the last on its grid, which would
 * leave the grid empty. Bringing one back is not here: it is a "back"
 * (`unhideOn`).
 */
import { findPane, findWorkspace, type DeckState } from "../../domain/deck";
import type { FrameAsk } from "../../ipc/generated/arrangement/FrameAsk";
import { onGrid, teamAsk } from "./frameKey";

/** Why a member may not be minimized: it is the last on its grid. */
export type MinimizeRefusal = { kind: "lastVisible" };

/**
 * Whether a member of the team `ask` frames may be minimized — null — or
 * why not: only while more than one member is on the grid — minimizing the
 * last would leave the grid empty. A maximized member is one tile, but the
 * others stay on the grid behind it, so it may still be minimized.
 */
export function minimizeRefusal(ask: FrameAsk): MinimizeRefusal | null {
  return onGrid(ask) > 1 ? null : { kind: "lastVisible" };
}

/** The steps a minimize takes, over the deck they are taken on. */
export interface MinimizeSteps {
  getSnapshot(): DeckState;
  minimize(workspaceId: string, paneId: string): void;
}

/** Minimize `paneId`, step by step over `steps`: refused while it is the
 * last on its grid (`minimizeRefusal` over its team's `teamAsk`); nothing
 * for a pane off the grid already, or one the deck does not have; else
 * minimized. The refusal, or null. */
export function minimizeOn(steps: MinimizeSteps, workspaceId: string, paneId: string): MinimizeRefusal | null {
  const { workspaces, viewByWs } = steps.getSnapshot();
  const ws = findWorkspace(workspaces, workspaceId);
  const pane = findPane(workspaces, workspaceId, paneId);
  if (ws === undefined || pane === undefined) return null;
  const ask = teamAsk(ws, viewByWs[workspaceId], pane.team.teamId);
  if (ask.view.hidden.includes(paneId)) return null;
  const refusal = minimizeRefusal(ask);
  if (refusal === null) steps.minimize(workspaceId, paneId);
  return refusal;
}
