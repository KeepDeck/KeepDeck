/**
 * What the stage asks the arrangement's frame for, and the key it holds the
 * answer by.
 *
 * A frame is asked for the open team of a workspace on the stage: the team,
 * its members in the deck's order, and the view the stage shows them in —
 * the members it keeps off the grid and the one it shows alone. Every part
 * is read through the stage's own slice (`stage.ts`, `paneVisibility.ts`,
 * `resolveFocus`), the same functions the stage reads, so nothing here
 * decides anything of its own.
 */
import {
  openTeamOf,
  resolveFocus,
  stagePanes,
  visiblePanes,
  visibleWorkspaces,
  type DeckState,
  type Workspace,
  type WorkspaceView,
} from "../../domain/deck";
import type { Frame } from "../../ipc/generated/arrangement/Frame";
import type { FrameAsk } from "../../ipc/generated/arrangement/FrameAsk";

/** The ask of the open team of a workspace on the stage, and its key. */
export interface StageAsk {
  workspaceId: string;
  ask: FrameAsk;
  key: string;
}

/** A frame and the ask it answers. */
export interface StageFrame {
  ask: FrameAsk;
  frame: Frame;
}

/** How many members `ask` keeps on the grid: every one not hidden. A
 * maximized one is shown alone, but the others stay on the grid behind it. */
export function onGrid(ask: FrameAsk): number {
  const hidden = new Set(ask.view.hidden);
  return ask.members.filter((member) => !hidden.has(member)).length;
}

/**
 * The frame `ws`'s stage asks for: its open team, the team's members in
 * the deck's order, those of them off the grid (minimized, or asleep in the
 * tray) and the one shown alone — or null at the cards level, where no team
 * is open and nothing is laid out.
 */
export function askOf(ws: Workspace, view: WorkspaceView | undefined): FrameAsk | null {
  const team = openTeamOf(ws, view);
  if (team === undefined) return null;
  const members = stagePanes(ws, view);
  const live = visiblePanes(members, view);
  const shown = new Set(live.map((pane) => pane.id));
  return {
    team: team.id,
    members: members.map((pane) => pane.id),
    view: {
      hidden: members.filter((pane) => !shown.has(pane.id)).map((pane) => pane.id),
      maximized: resolveFocus(live, view?.focus),
    },
  };
}

/** The key a frame is held by: everything its ask holds, and nothing else —
 * the frame depends on the ask alone, so the workspace is not in it. */
export function frameKey(ask: FrameAsk): string {
  return JSON.stringify([ask.team, ask.members, ask.view.hidden, ask.view.maximized]);
}

/** The asks of the stage over `state`: one per workspace it keeps mounted
 * (every one not archived) that has a team open, in the deck's order. */
export function stageAsks(state: DeckState): StageAsk[] {
  return visibleWorkspaces(state.workspaces).flatMap((ws) => {
    const ask = askOf(ws, state.viewByWs[ws.id]);
    return ask === null ? [] : [{ workspaceId: ws.id, ask, key: frameKey(ask) }];
  });
}
