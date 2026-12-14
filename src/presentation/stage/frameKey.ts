/**
 * What the stage asks the arrangement's frame for, and the key it holds the
 * answer by; and what a tile's first size is asked for.
 *
 * A frame is asked for a team of a workspace: the team, its members in the
 * deck's order, and the view the stage shows them in — the members it keeps
 * off the grid and the one it shows alone. The stage asks for its open team;
 * a tile's first size, for the team of its pane, open or not. Every part is
 * read through the stage's own slice (`stage.ts`, `onStage.ts`,
 * `resolveFocus`, `membersOf`), the same functions the stage reads, so
 * nothing here decides anything of its own.
 */
import {
  membersOf,
  openTeamOf,
  resolveFocus,
  visibleWorkspaces,
  type DeckState,
  type Pane,
  type Workspace,
  type WorkspaceView,
} from "../../domain/deck";
import type { Frame } from "../../ipc/generated/arrangement/Frame";
import type { FrameAsk } from "../../ipc/generated/arrangement/FrameAsk";
import type { StageMeasure } from "../../ipc/generated/arrangement/StageMeasure";
import type { TileAsk } from "../../ipc/generated/arrangement/TileAsk";
import { visiblePanes } from "./onStage";
import type { LineProperty } from "./stageCss";

/** The ask of the open team of a workspace on the stage, and its key. */
export interface StageAsk {
  workspaceId: string;
  ask: FrameAsk;
  key: string;
}

/** A frame and the ask it answers — and, while a divider's gesture rides
 * it, the grid's box's properties of the lines of it that ride the
 * gesture's line by a share of its way (`riddenFrame`). */
export interface StageFrame {
  ask: FrameAsk;
  frame: Frame;
  rides?: readonly LineProperty[];
}

/** How many members `ask` keeps on the grid: every one not hidden. A
 * maximized one is shown alone, but the others stay on the grid behind it. */
function onGrid(ask: FrameAsk): number {
  const hidden = new Set(ask.view.hidden);
  return ask.members.filter((member) => !hidden.has(member)).length;
}

/** Whether `ask` keeps at most one member on the grid (`onGrid`): a lone
 * tile fills the grid, so it has no other to be told apart from, and
 * minimizing it would leave the grid empty. */
export function aloneOnGrid(ask: FrameAsk): boolean {
  return onGrid(ask) < 2;
}

/**
 * The frame of `ws`'s team `teamId`, open on the stage or not: the team's
 * members in the deck's order, those of them off the grid (minimized, or
 * asleep in the tray) and the one shown alone — as the stage shows the team
 * once it is open.
 */
export function teamAsk(ws: Workspace, view: WorkspaceView | undefined, teamId: string): FrameAsk {
  const members = membersOf(ws, teamId);
  const live = visiblePanes(members, view);
  const shown = new Set(live.map((pane) => pane.id));
  return {
    team: teamId,
    members: members.map((pane) => pane.id),
    view: {
      hidden: members.filter((pane) => !shown.has(pane.id)).map((pane) => pane.id),
      maximized: resolveFocus(live, view?.focus),
    },
  };
}

/** The frame `ws`'s stage asks for: its open team's (`teamAsk`) — or null
 * at the cards level, where no team is open and nothing is laid out. */
export function askOf(ws: Workspace, view: WorkspaceView | undefined): FrameAsk | null {
  const team = openTeamOf(ws, view);
  return team === undefined ? null : teamAsk(ws, view, team.id);
}

/** What `pane`'s first size is asked for: its tile in its team's frame
 * (`teamAsk`) — open on the stage or not — at the `stage` as last measured,
 * if it was, with the docked panel's column standing in `ws` or not
 * (`dock`). */
export function tileAskOf(
  ws: Workspace,
  view: WorkspaceView | undefined,
  pane: Pick<Pane, "id" | "team">,
  stage: StageMeasure | null,
  dock: boolean,
): TileAsk {
  return { ...teamAsk(ws, view, pane.team.teamId), pane: pane.id, stage, dock };
}

/** The key a frame is held by: everything its ask holds, and nothing else —
 * the frame depends on the ask alone, so the workspace is not in it. An ask
 * that tells the view the team stands in now (`was`, a preview's) is keyed
 * by that view too: the tiles its frame says change depend on it. */
export function frameKey(ask: FrameAsk): string {
  const key = [ask.team, ask.members, ask.view.hidden, ask.view.maximized];
  return JSON.stringify(ask.was === undefined ? key : [...key, ask.was.hidden, ask.was.maximized]);
}

/** The asks of the stage over `state`: one per workspace it keeps mounted
 * (every one not archived) that has a team open, in the deck's order. */
export function stageAsks(state: DeckState): StageAsk[] {
  return visibleWorkspaces(state.workspaces).flatMap((ws) => {
    const ask = askOf(ws, state.viewByWs[ws.id]);
    return ask === null ? [] : [{ workspaceId: ws.id, ask, key: frameKey(ask) }];
  });
}
