/**
 * What a scenario of the stage reads on the app itself: the frame a
 * project's stage shows, a gesture's picture once it is pinned, the grid
 * each tile holds, the boxes the page's styles lay, what each pane's
 * program says of its terminal, and a team's shape as the machine's
 * snapshot says it — each waited for as the program's own word, never as
 * a pause.
 */
import { isDeepStrictEqual } from "node:util";
import { shownFrame, type PinnedGesture } from "../../app/stageGesture";
import type { ProjectRef } from "../../domain/projectInstance";
import { arrangementFrame } from "../../ipc/arrangement";
import type { FrameAsk } from "../../ipc/generated/arrangement/FrameAsk";
import type { TeamShape } from "../../ipc/generated/arrangement/TeamShape";
import type { Grid } from "../../ipc/generated/terminal/Grid";
import type { StageArea } from "../../ipc/generated/terminal/StageArea";
import type { StageFrame } from "../../presentation/stage/frameKey";
import { cssPx } from "../../presentation/stage/stageCss.test-support";
import type { Deck, PtySaid } from "./deck";
import type { Host } from "./host";

/** The stage of a window 1440 × 900: 1382 × 870 px. */
export const WIDE = { width: 1382, height: 870 };

/** The frame `project`'s stage shows now (`shownFrame`): the press's picture
 * while a gesture is pinned there, else the frame of the deck. */
export function shownNow(d: Deck, project: ProjectRef): StageFrame {
  const state = d.runtime.deckStore.getSnapshot();
  const at = state.projects.find((candidate) => candidate.id === project.id);
  const shown = at ? shownFrame(d.runtime.stageFrames, d.runtime.stageGesture, at, state.viewByProject[project.id]) : null;
  if (shown === null) throw new Error(`no frame on ${project.id}'s stage`);
  return shown;
}

/** Wait until the press's picture of the gesture `d`'s page started is
 * pinned — failing at once if the gesture ended first; the picture. */
export async function pictureOf(h: Host, d: Deck): Promise<PinnedGesture> {
  const gesture = d.runtime.stageGesture;
  await h.until("the press's picture is pinned, or the gesture over", () => gesture.getSnapshot() !== null || !gesture.held(), 15_000);
  const picture = gesture.getSnapshot();
  if (picture === null) throw new Error("the gesture ended before its picture was pinned");
  return picture;
}

/** The grid each tile of the team `ask` frames holds at the stage `area`,
 * by its pane: the cells the frame door counts its hole holds there. */
export async function gridsOf(ask: FrameAsk, area: StageArea): Promise<Map<string, Grid>> {
  const answer = await arrangementFrame([ask], area);
  if (answer.kind !== "framed") throw new Error(`the frame door laid no frame: ${JSON.stringify(answer)}`);
  return new Map(answer.framed.frames[0].tiles.flatMap(({ pane, cells }): [string, Grid][] => (cells === undefined ? [] : [[pane, cells.grid]])));
}

/** A tile's box on the stage, in px: [x, y, width, height]. */
export type Box = [number, number, number, number];

/** Each tile's box, by its pane, as a browser lays the sides `styles` gives
 * it on a grid of `area` whose own properties are `lines` — each side a
 * `calc()` over them. */
export function boxesAt(styles: [string, Record<string, string>][], lines: Readonly<Record<string, string | undefined>>, area: StageArea): Map<string, Box> {
  const line = (name: string) => lines[name];
  return new Map(
    styles.map(([pane, style]) => [
      pane,
      [cssPx(style.left, line, area.width), cssPx(style.top, line, area.height), cssPx(style.width, line, area.width), cssPx(style.height, line, area.height)],
    ]),
  );
}

/** What each pane's program of a deck whose agents tell their terminal's
 * size said of it, by its pane, once it says it holds the grid `grids`
 * gives its tile. */
export async function saidAt(h: Host, d: Deck, grids: ReadonlyMap<string, Grid>): Promise<Map<string, PtySaid>> {
  const said = new Map<string, PtySaid>();
  for (const [pane, grid] of grids) {
    await h.until(`${pane}'s program said its tile's grid ${JSON.stringify(grid)}`, () => isDeepStrictEqual(d.ptySize(pane)?.grid, grid), 15_000);
    const size = d.ptySize(pane);
    if (size === null) throw new Error(`${pane}'s program said no size`);
    said.set(pane, size);
  }
  return said;
}

/** How many resizes each of `panes`' programs heard between what they
 * said in `was` and in `now`. */
export const resizesFrom = (was: ReadonlyMap<string, PtySaid>, now: ReadonlyMap<string, PtySaid>, panes: readonly string[]): number[] =>
  panes.map((pane) => (now.get(pane)?.resized ?? NaN) - (was.get(pane)?.resized ?? NaN));

/** Wait until the deck's journal is flushed: its flush answered later is
 * a write of its own, and the deck stands still once it is. */
export const flushed = (h: Host, d: Deck) =>
  h.until("the deck's journal is flushed", () => d.runtime.deckStore.getSnapshot().journal.tail.length === 0, 15_000);

/** `team`'s shape as the machine's snapshot says it, heard once the
 * machine took everything the page fed it. */
export async function shapeOf(d: Deck, team: string): Promise<TeamShape | null> {
  return (await d.arrangement()).teams.find((shape) => shape.team === team) ?? null;
}

/** `team`'s shape once the page heard the machine's snapshot say other
 * than `was` of it: the machine tells the page's channel on a task of its
 * own, so the page may hear it after the door's answer. */
export async function shapeMovedFrom(h: Host, d: Deck, team: string, was: TeamShape | null): Promise<TeamShape | null> {
  const heard = () => d.runtime.arrangementFeed.snapshot()?.teams.find((shape) => shape.team === team) ?? null;
  await h.until(`the page heard the machine's snapshot of ${team}'s shape move`, () => !isDeepStrictEqual(heard(), was), 15_000);
  return heard();
}
