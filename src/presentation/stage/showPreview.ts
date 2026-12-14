/**
 * What a show would change, before it is made: the frame a chip's show of
 * its agent would ask for, read off a draft the person's own "show"
 * (`showOn`) is taken on — no second copy of what a show does — with the
 * view the stage shows the team in now; and how the preview draws the
 * frame that comes back.
 */
import { findPane, findWorkspace, type DeckState } from "../../domain/deck";
import type { Frame } from "../../ipc/generated/arrangement/Frame";
import type { FrameAsk } from "../../ipc/generated/arrangement/FrameAsk";
import { showOn, type RevealSteps } from "../paneViewActions";
import { teamAsk } from "./frameKey";
import { tileStyle, type TileStyle } from "./stageCss";
import type { UnhideSteps } from "./unhide";

/** The ask of `teamId`'s frame over `state` (`teamAsk`), or null for a
 * workspace the deck does not have. */
function askOver(state: DeckState, workspaceId: string, teamId: string): FrameAsk | null {
  const ws = findWorkspace(state.workspaces, workspaceId);
  return ws ? teamAsk(ws, state.viewByWs[workspaceId], teamId) : null;
}

/** The frame ask a show of `paneId` would make — its team's `teamAsk` after
 * `showOn`, taken step by step over `steps`, a draft — with the view it
 * stands in before any step as `was`; null for a pane the deck does not
 * have. */
export function showAskOn(steps: RevealSteps & UnhideSteps, workspaceId: string, paneId: string): FrameAsk | null {
  const state = steps.getSnapshot();
  const team = findPane(state.workspaces, workspaceId, paneId)?.team.teamId;
  if (team === undefined) return null;
  const was = askOver(state, workspaceId, team);
  if (was === null) return null;
  showOn(steps, workspaceId, paneId);
  const now = askOver(steps.getSnapshot(), workspaceId, team);
  return now === null ? null : { ...now, was: was.view };
}

/** How a tile of the preview is drawn: the pane the chip shows, one whose
 * tile the show changes, or one it leaves as it is. */
export type PreviewMark = "shown" | "changed" | "same";

/** A tile of the preview: its pane, named, where it lies in the grid's box,
 * and its mark. */
export interface PreviewTile {
  pane: string;
  name: string;
  style: TileStyle;
  mark: PreviewMark;
}

/** What the preview draws: each tile of `frame` with its name (`nameOf`)
 * and place, marked `shown` (the pane the chip shows, `shown`), `changed`
 * (in the frame's `changed`), or `same`. */
export function previewTiles(frame: Frame, shown: string, nameOf: (paneId: string) => string): PreviewTile[] {
  const changed = new Set(frame.changed ?? []);
  return frame.tiles.map((tile) => ({
    pane: tile.pane,
    name: nameOf(tile.pane),
    style: tileStyle(tile),
    mark: tile.pane === shown ? "shown" : changed.has(tile.pane) ? "changed" : "same",
  }));
}
