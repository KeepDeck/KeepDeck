import { teamFullMessage } from "./placementRefusals";
import { membersOf } from "./teams/collection";
import type { Workspace } from "./workspaces";

/** Max agents ONE TEAM holds at once — a hard product cap, measured where
 * a pane joins a team. A workspace holds as many teams as it likes. */
export const MAX_PANES = 16;

/** The error thrown when a pane can't join because its team is at
 * `MAX_PANES` — one string for every add/fork/resume seam that guards the
 * cap. The wording lives with the other refusals; the cap lives here, with
 * the grid it is a property of. */
export const TEAM_FULL_MESSAGE = teamFullMessage(MAX_PANES);

/** Whether `teamId` already holds `MAX_PANES` agents — the one cap rule, for
 * the doors that offer a member and the seam that lands one. `except` is a
 * pane already counted that is moving rather than joining. */
export function teamFull(
  ws: Pick<Workspace, "panes">,
  teamId: string,
  except?: string,
): boolean {
  return !teamTakes(ws, teamId, 1, except);
}

/** Whether `teamId` has room for `count` more agents — members landing
 * together counted as one landing. */
export function teamTakes(
  ws: Pick<Workspace, "panes">,
  teamId: string,
  count: number,
  except?: string,
): boolean {
  return membersOf(ws, teamId).filter((member) => member.id !== except).length + count <= MAX_PANES;
}

/** Why no member can be added to `teamId`, in the words every door says it
 * with — or null when one can. */
export function memberRefusal(ws: Pick<Workspace, "panes">, teamId: string): string | null {
  return teamFull(ws, teamId) ? TEAM_FULL_MESSAGE : null;
}

/** Geometry of the deck grid: a square-ish column count, filled row by row. */
export interface GridGeometry {
  columns: number;
  rows: number;
}

/**
 * Deck grid geometry for `count` panes (`1..=MAX_PANES`). The column count is
 * square-driven (`⌈√count⌉`) so the grid stays roughly square, and the row count
 * is only as many as needed to hold the panes (`⌈count / columns⌉`) — so there
 * are no empty trailing rows and the grid shrinks as panes are closed.
 */
export function paneGrid(count: number): GridGeometry {
  if (!Number.isInteger(count) || count < 1 || count > MAX_PANES) {
    throw new RangeError(
      `pane count must be an integer in 1..=${MAX_PANES}, got ${count}`,
    );
  }
  const columns = Math.ceil(Math.sqrt(count));
  const rows = Math.ceil(count / columns);
  return { columns, rows };
}

/** CSS `grid-template-*` value spreading `count` equal tracks. */
export function gridTracks(count: number): string {
  return `repeat(${count}, 1fr)`;
}

/**
 * CSS column-track count for `count` panes: the least common multiple of the
 * conceptual columns and the last row's pane count, so EVERY row can divide its
 * width into equal panes (e.g. a 2-pane last row under 3 columns needs 6 tracks
 * so each last-row pane spans 3 = exactly half).
 */
export function paneGridTrackColumns(count: number): number {
  const { columns, rows } = paneGrid(count);
  const lastRowCount = count - columns * (rows - 1);
  return lcm(columns, lastRowCount);
}

/**
 * How many CSS column tracks the pane at `index` (row-major, 0-based) spans.
 * Panes in the same row get the SAME span (equal width); a row's spans always
 * sum to [`paneGridTrackColumns`], so an incomplete last row fills the full
 * width with equal-width panes and no gaps.
 */
export function paneColumnSpan(index: number, count: number): number {
  const { columns, rows } = paneGrid(count);
  const lastRowStart = columns * (rows - 1);
  const lastRowCount = count - lastRowStart;
  // The track count MUST come from the same formula the grid template uses —
  // spans divide it exactly, so a drifted copy would misalign every
  // non-square grid.
  const total = paneGridTrackColumns(count);
  return index < lastRowStart ? total / columns : total / lastRowCount;
}

function gcd(a: number, b: number): number {
  while (b !== 0) {
    [a, b] = [b, a % b];
  }
  return a;
}

function lcm(a: number, b: number): number {
  return (a / gcd(a, b)) * b;
}
