// @vitest-environment happy-dom
import { isDeepStrictEqual } from "node:util";
import { afterEach, describe, expect, it } from "vitest";
import { shownFrame, type CornerGestureAsk, type GestureAsk, type PinnedCorner, type PinnedDivider, type PinnedGesture } from "../../app/stageGesture";
import { gestureSides } from "../../components/deck/GestureLabels.test-support";
import { startTerminalSurface } from "../../app/terminalSurface";
import { NO_CALLS } from "../../app/terminalSurface.test-support";
import type { WorkspaceRef } from "../../domain/workspaceInstance";
import { arrangementFrame } from "../../ipc/arrangement";
import type { Corner } from "../../ipc/generated/arrangement/Corner";
import type { Divider } from "../../ipc/generated/arrangement/Divider";
import type { Frame } from "../../ipc/generated/arrangement/Frame";
import type { FrameAsk } from "../../ipc/generated/arrangement/FrameAsk";
import type { TeamShape } from "../../ipc/generated/arrangement/TeamShape";
import type { SessionId } from "../../ipc/generated/lifecycle/SessionId";
import type { CssRect } from "../../ipc/generated/terminal/CssRect";
import type { Grid } from "../../ipc/generated/terminal/Grid";
import type { StageArea } from "../../ipc/generated/terminal/StageArea";
import type { Size } from "../../ipc/generated/window/Size";
import { openSession } from "../../ipc/session";
import { inputTerminal } from "../../ipc/terminal";
import type { StageFrame } from "../../presentation/stage/frameKey";
import { boundaryStyle, dividerStyle, gestureLine, tileStyle } from "../../presentation/stage/stageCss";
import { cssPx } from "../../presentation/stage/stageCss.test-support";
import { cornerPast, cornerPoint, gestureView, trackPoint } from "../../presentation/stage/trackPoint";
import { boxOf, startDeck, type Deck, type PtySaid } from "./deck";
import { answersTo, callsOf, useHost, type Host } from "./host";
import { STUB_AGENT } from "./stubPlugin";
import { displayed, heardFrom, laid, paneShell, type Laid } from "./terminals";

/** The stage a scenario's gesture is asked at: 800 × 500 px. */
const STAGE = { width: 800, height: 500 };

/** The stage of a window 1440 × 900: 1382 × 870 px. */
const WIDE = { width: 1382, height: 870 };

/** A release this far from the press, in px — well short of any stop: the
 * boundary goes with the cursor. */
const FAR = 40;

/** A corner's release this far down from the press, in px — two cells of
 * the display, well short of any stop: the boundary across the box goes
 * with the cursor. */
const FAR_DOWN = 32;

/** A release this close to the press, in px: within 6 px of where the even
 * grid stands the boundary. */
const NEAR = 5;

const DONE = { kind: "done" } as const;

/** The frame `ws`'s stage shows now (`shownFrame`): the press's picture
 * while a divider's gesture is pinned there, else the frame of the deck. */
function shownNow(d: Deck, ws: WorkspaceRef): StageFrame {
  const state = d.runtime.deckStore.getSnapshot();
  const at = state.workspaces.find((candidate) => candidate.id === ws.id);
  const shown = at ? shownFrame(d.runtime.stageFrames, d.runtime.stageGesture, at, state.viewByWs[ws.id]) : null;
  if (shown === null) throw new Error(`no frame on ${ws.id}'s stage`);
  return shown;
}

/** The divider `shown` lays between `before` and `after`. */
function dividerOf(shown: StageFrame, before: string, after: string): Divider {
  const divider = shown.frame.dividers.find(({ between }) => between.before === before && between.after === after);
  if (divider === undefined) throw new Error(`no divider between ${before} and ${after}: ${JSON.stringify(shown.frame.dividers)}`);
  return divider;
}

/** `divider` of `team`'s frame `shown` pressed on `ws`'s stage, moving
 * with the boundaries linked to it. */
const pressOf = (ws: WorkspaceRef, team: string, shown: StageFrame, divider: Divider): GestureAsk => ({
  workspaceId: ws.id,
  team,
  ask: shown.ask,
  between: divider.between,
  alone: false,
});

/** Wait until the press's picture of the gesture `d`'s page started is
 * pinned — failing at once if the gesture ended first; the picture. */
async function pictureOf(h: Host, d: Deck): Promise<PinnedGesture> {
  const gesture = d.runtime.stageGesture;
  await h.until("the press's picture is pinned, or the gesture over", () => gesture.getSnapshot() !== null || !gesture.held(), 15_000);
  const picture = gesture.getSnapshot();
  if (picture === null) throw new Error("the gesture ended before its picture was pinned");
  return picture;
}

/** `picture` as a divider's press's picture — failing at once if it is a
 * corner's. */
function dividerPicture(picture: PinnedGesture): PinnedDivider {
  if (picture.kind !== "divider") throw new Error(`a ${picture.kind}'s picture pinned where a divider's was pressed`);
  return picture;
}

/** `corner` of `team`'s frame `shown` pressed on `ws`'s stage, its
 * boundaries moving with those linked to them. */
const cornerPressOf = (ws: WorkspaceRef, team: string, shown: StageFrame, corner: Corner): CornerGestureAsk => ({
  workspaceId: ws.id,
  team,
  ask: shown.ask,
  corner,
  alone: false,
});

/** `picture` as a corner's press's picture — failing at once if it is a
 * divider's. */
function cornerPicture(picture: PinnedGesture): PinnedCorner {
  if (picture.kind !== "corner") throw new Error(`a ${picture.kind}'s picture pinned where a corner was pressed`);
  return picture;
}

/** The grid each tile of the team `ask` frames holds at the stage `area`,
 * by its pane: the cells the frame door counts its hole holds there. */
async function gridsOf(ask: FrameAsk, area: StageArea): Promise<Map<string, Grid>> {
  const answer = await arrangementFrame([ask], area);
  if (answer.kind !== "framed") throw new Error(`the frame door laid no frame: ${JSON.stringify(answer)}`);
  return new Map(answer.framed.frames[0].tiles.flatMap(({ pane, cells }): [string, Grid][] => (cells === undefined ? [] : [[pane, cells.grid]])));
}

/** A tile's box on the stage, in px: [x, y, width, height]. */
type Box = [number, number, number, number];

/** Each tile's box, by its pane, as a browser lays the sides `styles` gives
 * it on a grid of `area` whose own properties are `lines` — each side a
 * `calc()` over them. */
function boxesAt(styles: [string, Record<string, string>][], lines: Readonly<Record<string, string | undefined>>, area: typeof WIDE): Map<string, Box> {
  const line = (name: string) => lines[name];
  return new Map(
    styles.map(([pane, style]) => [
      pane,
      [cssPx(style.left, line, area.width), cssPx(style.top, line, area.height), cssPx(style.width, line, area.width), cssPx(style.height, line, area.height)],
    ]),
  );
}

/** The box of each tile of `frame` at the stage, as the page's styles lay
 * its hole. */
const boxesOf = (frame: Frame): Map<string, Size> => new Map(frame.tiles.map(({ pane, hole }) => [pane, boxOf(hole, STAGE)]));

/** How much the box of each tile of `was` grew in `now`, by its pane: its
 * width and its height, px — none for a tile `now` has not. */
function grownFrom(was: Frame, now: Frame): Map<string, Size> {
  const after = boxesOf(now);
  return new Map(
    [...boxesOf(was)].flatMap(([pane, box]): [string, Size][] => {
      const grown = after.get(pane);
      return grown === undefined ? [] : [[pane, { width: grown.width - box.width, height: grown.height - box.height }]];
    }),
  );
}

/**
 * A divider's release, end to end on the app itself: the gesture's owner
 * (`runtime.stageGesture`) as the page holds it, its press's picture asked
 * of the real track and frame doors, its release asked of the real ask
 * door as an item of the team's shape. What is waited for is the program's
 * own word: the gesture's picture pinned, the door's outcome, the machine's
 * snapshot as the page hears it, the deck's once its journal is flushed,
 * and the hint channel. A corner's release goes by the same doors, its two
 * tracks asked of the track door as one press; and where the scenario's
 * agents tell their terminal's size, their programs' own word on it.
 */
describe("a divider's release, on the host", () => {
  const host = useHost();
  let deck: Deck | null = null;

  afterEach(() => {
    deck?.dispose();
    deck = null;
  });

  /** A team of three up and bound — its lead, then two more, in the deck's
   * order — open on the stage, every member shown, nothing of it owed: no
   * command of it lands on the deck while the scenario reads it. */
  async function threeUp(d: Deck) {
    const ws = await d.workspaceUp();
    const lead = await d.addAgent({ role: "lead" });
    await d.upAndBound(lead);
    const team = d.pane(lead).team.teamId;
    expect(await d.runtime.stageActions.enterTeam(ws.id, team)).toEqual(DONE);
    const first = await d.memberUp(team, "impl-1");
    const second = await d.memberUp(team, "impl-2");
    await host().until("the team is up, nothing of it owed", () => d.settled(), 15_000);
    return { ws, team, lead, first, second };
  }

  /** Press the divider `ask` names; the press's picture once it is pinned. */
  async function pinned(d: Deck, ask: GestureAsk): Promise<PinnedDivider> {
    d.runtime.stageGesture.start(ask);
    return dividerPicture(await pictureOf(host(), d));
  }

  /** Press the corner `ask` names; the press's picture once it is pinned. */
  async function pinnedCorner(d: Deck, ask: CornerGestureAsk): Promise<PinnedCorner> {
    d.runtime.stageGesture.startCorner(ask);
    return cornerPicture(await pictureOf(host(), d));
  }

  /** What each pane's program of a deck whose agents tell their terminal's
   * size said of it, by its pane, once it says it holds the grid `grids`
   * gives its tile. */
  async function saidAt(d: Deck, grids: ReadonlyMap<string, Grid>): Promise<Map<string, PtySaid>> {
    const said = new Map<string, PtySaid>();
    for (const [pane, grid] of grids) {
      await host().until(`${pane}'s program said its tile's grid ${JSON.stringify(grid)}`, () => isDeepStrictEqual(d.ptySize(pane)?.grid, grid), 15_000);
      const size = d.ptySize(pane);
      if (size === null) throw new Error(`${pane}'s program said no size`);
      said.set(pane, size);
    }
    return said;
  }

  /** How many resizes each of `panes`' programs heard between what they
   * said in `was` and in `now`. */
  const resizesFrom = (was: ReadonlyMap<string, PtySaid>, now: ReadonlyMap<string, PtySaid>, panes: readonly string[]): number[] =>
    panes.map((pane) => (now.get(pane)?.resized ?? NaN) - (was.get(pane)?.resized ?? NaN));

  /** Wait until the deck's journal is flushed: its flush answered later is
   * a write of its own, and the deck stands still once it is. */
  const flushed = (d: Deck) =>
    host().until("the deck's journal is flushed", () => d.runtime.deckStore.getSnapshot().journal.tail.length === 0, 15_000);

  /** `team`'s shape as the machine's snapshot says it, heard once the
   * machine took everything the page fed it. */
  async function shapeOf(d: Deck, team: string): Promise<TeamShape | null> {
    return (await d.arrangement()).teams.find((shape) => shape.team === team) ?? null;
  }

  /** `team`'s shape once the page heard the machine's snapshot say other
   * than `was` of it: the machine tells the page's channel on a task of its
   * own, so the page may hear it after the door's answer. */
  async function shapeMovedFrom(d: Deck, team: string, was: TeamShape | null): Promise<TeamShape | null> {
    const heard = () => d.runtime.arrangementFeed.snapshot()?.teams.find((shape) => shape.team === team) ?? null;
    await host().until(`the page heard the machine's snapshot of ${team}'s shape move`, () => !isDeepStrictEqual(heard(), was), 15_000);
    return heard();
  }

  it("minimizes the side a release takes past its least size as Minimize Agent does — the deck written, its journal flushed, the plaque shown — and the plaque's Undo brings it back on the grid", async () => {
    const d = (deck = await startDeck(host(), {}, { stage: STAGE }));
    const { ws, team, lead, first, second } = await threeUp(d);
    const gesture = d.runtime.stageGesture;
    // The even grid of three: the lead and the first in a row, the second
    // in a row of its own under them — the boundary over it between them.
    const shown = shownNow(d, ws);
    const divider = dividerOf(shown, first, second);
    expect(divider.axis).toBe("down");

    const mark = host().tape.length;
    const { track } = await pinned(d, pressOf(ws, team, shown, divider));
    // Going down, the boundary shrinks the last row: its side the second
    // alone, minimized by a release past its least size.
    expect(track.after.side).toEqual([second]);
    expect(trackPoint(track, track.after.past).mark).toBe("past");
    await gesture.release(track.after.past);
    expect([gesture.getSnapshot(), gesture.held()]).toEqual([null, false]);

    // The machine took the step its release asked — the shape as it was —
    // and the stage minimized its side by the same door as Minimize Agent.
    expect(callsOf(host(), "arrangement_ask", mark)).toEqual([{ team, intent: { kind: "gestureMinimized", panes: [second] } }]);
    expect(answersTo(host(), "arrangement_ask", mark)).toEqual([{ rev: expect.any(Number), outcome: { kind: "applied", step: { kind: "minimized", panes: [second] } } }]);
    await flushed(d);
    expect(d.runtime.deckStore.getSnapshot().viewByWs[ws.id]?.minimized).toEqual([second]);
    const left = shownNow(d, ws);
    expect(left.ask.view.hidden).toEqual([second]);
    expect(left.frame.tiles.map(({ pane }) => pane)).toEqual([lead, first]);
    const plaque = d.runtime.hints.current();
    expect(plaque).toEqual({ kind: "shaped", workspaceId: ws.id, team, step: { kind: "minimized", panes: [second] } });
    if (plaque?.kind !== "shaped") throw new Error("no plaque in the hint channel");

    // The plaque's Undo: the second shown again, on the grid where it was.
    expect(await d.runtime.stageActions.undoPlaque(plaque)).toEqual({ kind: "done", outcome: { kind: "undone", unhide: [second] } });
    await flushed(d);
    expect(d.runtime.deckStore.getSnapshot().viewByWs[ws.id]?.minimized).toBeUndefined();
    expect(shownNow(d, ws).frame).toEqual(shown.frame);
  });

  it("takes a release's plaque down once another boundary of the team is resized: the machine's one step of the team is the resize, not the minimize the plaque names", async () => {
    const d = (deck = await startDeck(host(), {}, { stage: STAGE }));
    const { ws, team, lead, first, second } = await threeUp(d);
    const gesture = d.runtime.stageGesture;
    // The second minimized by a release past its least size: the plaque up.
    const shown = shownNow(d, ws);
    const minimized = await pinned(d, pressOf(ws, team, shown, dividerOf(shown, first, second)));
    await gesture.release(minimized.track.after.past);
    await flushed(d);
    expect(d.runtime.hints.current()).toEqual({ kind: "shaped", workspaceId: ws.id, team, step: { kind: "minimized", panes: [second] } });
    const before = await shapeOf(d, team);
    expect(before?.undo).toEqual({ kind: "minimized", panes: [second] });

    // The boundary between the lead and the first, dragged while it is up.
    const left = shownNow(d, ws);
    const mark = host().tape.length;
    await pinned(d, pressOf(ws, team, left, dividerOf(left, lead, first)));
    await gesture.release(FAR);
    expect(answersTo(host(), "arrangement_ask", mark)).toEqual([{ rev: expect.any(Number), outcome: { kind: "applied", step: { kind: "resized" } } }]);
    expect((await shapeMovedFrom(d, team, before))?.undo).toEqual({ kind: "resized" });
    expect(d.runtime.hints.current()).toBeNull();
  });

  it("writes nothing for a release within 6 px of the even grid, and a release further as two shares of the divider's neighbours — the team's own shape, the press's picture kept until the stage holds the frame of the state it made", async () => {
    const d = (deck = await startDeck(host(), {}, { stage: STAGE }));
    const { ws, team, lead, first, second } = await threeUp(d);
    const gesture = d.runtime.stageGesture;
    // The even grid of three: the divider between the lead and the first,
    // in their row.
    const even = shownNow(d, ws);
    const divider = dividerOf(even, lead, first);
    expect(divider.axis).toBe("across");
    const evenShape = await shapeOf(d, team);
    expect(evenShape).toMatchObject({ custom: false, undo: null });

    // Released within 6 px of where the even grid stands it: the door says
    // nothing changed, the machine keeps no row of the team, and nothing is
    // shown — the stage's frame as it was.
    let mark = host().tape.length;
    const near = await pinned(d, pressOf(ws, team, even, divider));
    expect(trackPoint(near.track, NEAR)).toEqual({ by: NEAR, way: "after", mark: "free" });
    await gesture.release(NEAR);
    expect(callsOf(host(), "arrangement_ask", mark)).toEqual([
      { team, intent: { kind: "resize", track: { frame: even.ask, area: STAGE, between: divider.between, alone: false }, by: NEAR } },
    ]);
    expect(answersTo(host(), "arrangement_ask", mark)).toEqual([{ rev: expect.any(Number), outcome: { kind: "unchanged" } }]);
    expect(await shapeOf(d, team)).toEqual(evenShape);
    expect(d.runtime.hints.current()).toBeNull();
    expect(shownNow(d, ws).frame).toEqual(even.frame);

    // Released further: the press's picture stays until the release's item
    // has ended, its view written once the frame of the state it made is
    // in. What the stage shows as the picture goes is that frame.
    let pictured = false;
    let shownAsItWent: StageFrame | null = null;
    const stop = gesture.subscribe(() => {
      if (gesture.getSnapshot() !== null) pictured = true;
      else if (pictured && shownAsItWent === null) shownAsItWent = shownNow(d, ws);
    });
    mark = host().tape.length;
    try {
      const far = await pinned(d, pressOf(ws, team, even, divider));
      expect(trackPoint(far.track, FAR)).toEqual({ by: FAR, way: "after", mark: "free" });
      await gesture.release(FAR);
    } finally {
      stop();
    }
    expect(answersTo(host(), "arrangement_ask", mark)).toEqual([{ rev: expect.any(Number), outcome: { kind: "applied", step: { kind: "resized" } } }]);
    expect(await shapeMovedFrom(d, team, evenShape)).toMatchObject({ team, custom: true, places: [lead, first, second], undo: { kind: "resized" } });
    // No plaque: the change stands under the hand that made it.
    expect(d.runtime.hints.current()).toBeNull();
    if (shownAsItWent === null) throw new Error("the press's picture never went");
    const went: StageFrame = shownAsItWent;
    // Two shares: the lead wider by the boundary's travel and the first
    // narrower by it, in their row as tall as before; the second as it was.
    const was = boxesOf(even.frame);
    const now = boxesOf(went.frame);
    const box = (boxes: Map<string, Size>, pane: string): Size => {
      const found = boxes.get(pane);
      if (found === undefined) throw new Error(`no tile of ${pane}`);
      return found;
    };
    expect(box(now, lead).width).toBeCloseTo(box(was, lead).width + FAR, 6);
    expect(box(now, first).width).toBeCloseTo(box(was, first).width - FAR, 6);
    expect([box(now, lead).height, box(now, first).height]).toEqual([box(was, lead).height, box(was, first).height]);
    expect(box(now, second)).toEqual(box(was, second));
    // That frame is the stage's still, and the frame door lays the team so.
    expect(shownNow(d, ws)).toEqual(went);
    const answer = await arrangementFrame([even.ask]);
    expect(answer.kind === "framed" ? answer.framed.frames : answer).toEqual([went.frame]);
  });

  /** `source`'s conversation forked onto `team` of `ws`, as an agent asks
   *  for it: the fork's pane once it is up and bound, nothing of it owed,
   *  and the stage showing it under `source` — halved with it. */
  async function forkedUnder(d: Deck, ws: WorkspaceRef, team: string, source: string): Promise<string> {
    const sessionId = await d.upAndBound(source);
    const asked = await d.runtime.orchestrator.forkSession(ws.id, { agent: STUB_AGENT, sessionId, cwd: host().work }, { role: "impl-4", team, asker: "agent" });
    if (asked.kind !== "accepted") throw new Error(`no fork: ${JSON.stringify(asked)}`);
    const fork = asked.minted.panes[0];
    if (!fork) throw new Error("the fork minted no pane");
    await d.upAndBound(fork);
    await host().until("the fork is over, nothing of it owed", () => d.settled() && host().journalEmpty(), 15_000);
    await host().until(
      "the stage shows the fork under its source",
      () => shownNow(d, ws).frame.dividers.some(({ between, axis }) => between.before === source && between.after === fork && axis === "down"),
      15_000,
    );
    return fork;
  }

  it("stands each tile of the gesture's picture where the release lays it, a split inside a part that moves going its share of the way — no tile crossed or gone", async () => {
    const d = (deck = await startDeck(host(), {}, { stage: WIDE }));
    const { ws, team, lead, first, second } = await threeUp(d);
    const third = await d.memberUp(team, "impl-3");
    await host().until("the four are up, nothing of them owed", () => d.settled(), 15_000);
    const gesture = d.runtime.stageGesture;

    // The even grid of four — the lead and the first over the second and
    // the third — its boundary across, one line for both rows, 100 px right.
    const even = shownNow(d, ws);
    const across = await pinned(d, pressOf(ws, team, even, dividerOf(even, lead, first)));
    expect(trackPoint(across.track, 100)).toEqual({ by: 100, way: "after", mark: "free" });
    await gesture.release(100);
    // The first forked: the fork under it, the two halves of its place.
    const fork = await forkedUnder(d, ws, team, first);
    expect(third).not.toBe(fork);

    // The boundary between the rows pushed 240 px up: it stands at the
    // first's and the fork's least size, 235 px up, each holding 72 × 4.
    const shown = shownNow(d, ws);
    const picture = await pinned(d, pressOf(ws, team, shown, dividerOf(shown, fork, second)));
    const point = trackPoint(picture.track, -240);
    expect(point.way).toBe("before");
    expect(point.mark).not.toBe("past");
    expect(Math.abs(point.by + 235)).toBeLessThanOrEqual(0.5);
    const said = new Map(gestureView(picture.track, point, picture.after, () => null).map(({ pane, text }) => [pane, text.split("\n")[0]]));
    expect([said.get(first), said.get(fork)]).toEqual(["72×4", "72×4"]);

    // The gesture's DOM there: the grid's lines as the picture lays them,
    // the gesture's line written as the drag writes it, and the layer's
    // boxes over the tiles.
    const line = gestureLine(picture.frame, picture.track, point.by);
    const gestureLines = { ...boundaryStyle(picture.frame, picture.rides), [line.name]: line.value };
    const ridden = boxesAt(gestureSides(picture.frame), gestureLines, WIDE);

    // Released there: the frame the stage shows of the state it made.
    await gesture.release(-240);
    expect([gesture.getSnapshot(), gesture.held()]).toEqual([null, false]);
    const after = shownNow(d, ws);
    const laid = boxesAt(
      after.frame.tiles.map((tile) => [tile.pane, tileStyle(tile)]),
      boundaryStyle(after.frame),
      WIDE,
    );
    expect([...ridden.keys()].sort()).toEqual([...laid.keys()].sort());
    for (const [pane, box] of ridden) {
      const want = laid.get(pane);
      if (want === undefined) throw new Error(`no tile of ${pane} after the release`);
      box.forEach((px, at) => expect(px, `${pane}'s box ${String(at)}`).toBeCloseTo(want[at], 6));
      expect(box[3], `${pane}'s height`).toBeGreaterThan(2);
    }
    // Each handle down the box — the one between the first and the fork
    // too — stands where the release lays it.
    const topOf = (divider: Divider, lines: Readonly<Record<string, string | undefined>>) =>
      cssPx(dividerStyle(divider).top, (name) => lines[name], WIDE.height);
    const handles = picture.frame.dividers.filter(({ axis }) => axis === "down");
    expect(handles.map(({ between }) => between)).toContainEqual({ before: first, after: fork });
    for (const handle of handles) {
      const now = dividerOf(after, handle.between.before, handle.between.after);
      expect(topOf(handle, gestureLines), JSON.stringify(handle.between)).toBeCloseTo(topOf(now, boundaryStyle(after.frame)), 6);
    }
    // The first and the fork hold the grid the gesture showed them.
    const grids = await gridsOf(after.ask, WIDE);
    expect([first, fork].map((pane) => grids.get(pane))).toEqual([
      { cols: 72, rows: 4 },
      { cols: 72, rows: 4 },
    ]);
  });

  it("asks a corner's release as one item — both its boundaries one step of the team's shape, no plaque — each member it moves hearing one resize, to its tile's grid; Undo from the team's ⋯ takes both back in one step", async () => {
    const d = (deck = await startDeck(host(), { sizes: true }, { stage: STAGE, lay: "tiles" }));
    const { ws, team, lead, first, second } = await threeUp(d);
    const panes = [lead, first, second];
    const gesture = d.runtime.stageGesture;
    // The even grid of three: the boundary between the lead and the first
    // ends on the one over the second — a T.
    const even = shownNow(d, ws);
    expect(even.frame.corners).toEqual([{ across: [{ before: lead, after: first }], down: [{ before: first, after: second }] }]);
    const [corner] = even.frame.corners;
    const evenShape = await shapeOf(d, team);
    expect(evenShape).toMatchObject({ custom: false, undo: null });
    // Each program says the grid its tile holds there.
    const evenGrids = await gridsOf(even.ask, STAGE);
    const pressed = await saidAt(d, evenGrids);

    // Pressed: the track door asked for the corner's two tracks, as one
    // press. Released FAR across and FAR_DOWN down: each boundary with the
    // cursor.
    const asked = { frame: even.ask, area: STAGE, across: corner.across[0], down: corner.down[0], alone: false };
    const travel = { x: FAR, y: FAR_DOWN };
    const mark = host().tape.length;
    const picture = await pinnedCorner(d, cornerPressOf(ws, team, even, corner));
    expect(callsOf(host(), "arrangement_track", mark)[0]).toEqual({ ask: { kind: "corner", ...asked } });
    expect(cornerPoint(picture.corner, travel)).toEqual({ across: { by: FAR, way: "after", mark: "free" }, down: { by: FAR_DOWN, way: "after", mark: "free" } });
    await gesture.releaseCorner(travel);
    expect([gesture.getSnapshot(), gesture.held()]).toEqual([null, false]);

    // One item asked of the machine, both boundaries in it, and one step
    // taken: the team's own shape. No plaque: the change stands under the
    // hand that made it.
    expect(callsOf(host(), "arrangement_ask", mark)).toEqual([{ team, intent: { kind: "resizeCorner", corner: asked, by: { across: FAR, down: FAR_DOWN } } }]);
    expect(answersTo(host(), "arrangement_ask", mark)).toEqual([{ rev: expect.any(Number), outcome: { kind: "applied", step: { kind: "resized" } } }]);
    const resized = await shapeMovedFrom(d, team, evenShape);
    expect(resized).toMatchObject({ team, custom: true, places: panes, undo: { kind: "resized" } });
    expect(d.runtime.hints.current()).toBeNull();

    // Both splits moved: the lead wider and the first narrower by the
    // boundary across's travel, their row taller by the one down's, the
    // second's row shorter by it — and each program hears one resize, to
    // the grid its tile holds now.
    const moved = shownNow(d, ws);
    const grown = grownFrom(even.frame, moved.frame);
    const wanted: [string, Size][] = [
      [lead, { width: FAR, height: FAR_DOWN }],
      [first, { width: -FAR, height: FAR_DOWN }],
      [second, { width: 0, height: -FAR_DOWN }],
    ];
    for (const [pane, { width, height }] of wanted) {
      expect(grown.get(pane)?.width, `${pane}'s width`).toBeCloseTo(width, 6);
      expect(grown.get(pane)?.height, `${pane}'s height`).toBeCloseTo(height, 6);
    }
    const released = await saidAt(d, await gridsOf(moved.ask, STAGE));
    expect(resizesFrom(pressed, released, panes)).toEqual([1, 1, 1]);

    // Undo from the team's ⋯: one item asked, both boundaries back in one
    // step — the even grid, each program one resize back to its grid there.
    const undoMark = host().tape.length;
    expect(await d.runtime.stageActions.shape(ws.id, team, { intent: { kind: "undo" }, asker: "crumb" })).toEqual({
      kind: "done",
      outcome: { kind: "undone", unhide: [] },
    });
    expect(callsOf(host(), "arrangement_ask", undoMark)).toEqual([{ team, intent: { kind: "undo" } }]);
    expect(await shapeMovedFrom(d, team, resized)).toEqual(evenShape);
    expect(shownNow(d, ws).frame).toEqual(even.frame);
    expect(resizesFrom(released, await saidAt(d, evenGrids), panes)).toEqual([1, 1, 1]);
  });

  it("takes a release's plaque down once a corner of the team is resized: the machine's one step of the team is the corner's resize, not the minimize the plaque names", async () => {
    const d = (deck = await startDeck(host(), {}, { stage: STAGE }));
    const { ws, team, lead, first, second } = await threeUp(d);
    const third = await d.memberUp(team, "impl-3");
    await host().until("the four are up, nothing of them owed", () => d.settled(), 15_000);
    const gesture = d.runtime.stageGesture;
    // The even grid of four: the third minimized by a release past its
    // least size of the second row's boundary across, moved alone — the
    // plaque up.
    const four = shownNow(d, ws);
    const minimized = await pinned(d, { ...pressOf(ws, team, four, dividerOf(four, second, third)), alone: true });
    expect(minimized.track.after.side).toEqual([third]);
    await gesture.release(minimized.track.after.past);
    await flushed(d);
    expect(d.runtime.hints.current()).toEqual({ kind: "shaped", workspaceId: ws.id, team, step: { kind: "minimized", panes: [third] } });
    const before = await shapeOf(d, team);
    expect(before?.undo).toEqual({ kind: "minimized", panes: [third] });

    // The corner of the three left — the boundary between the lead and the
    // first ends on the one over the second, a T — dragged while it is up.
    const left = shownNow(d, ws);
    expect(left.frame.corners).toEqual([{ across: [{ before: lead, after: first }], down: [{ before: first, after: second }] }]);
    const mark = host().tape.length;
    await pinnedCorner(d, cornerPressOf(ws, team, left, left.frame.corners[0]));
    await gesture.releaseCorner({ x: FAR, y: FAR_DOWN });
    expect(answersTo(host(), "arrangement_ask", mark)).toEqual([{ rev: expect.any(Number), outcome: { kind: "applied", step: { kind: "resized" } } }]);
    expect((await shapeMovedFrom(d, team, before))?.undo).toEqual({ kind: "resized" });
    expect(d.runtime.hints.current()).toBeNull();
  });

  it("minimizes the sides of both ways a corner's release takes past their least sizes in one step, as Minimize Agent does — the deck written, its journal flushed, one plaque shown — and the plaque's Undo brings them all back on the grid", async () => {
    const d = (deck = await startDeck(host(), {}, { stage: STAGE }));
    const { ws, team, lead, first, second } = await threeUp(d);
    const third = await d.memberUp(team, "impl-3");
    await host().until("the four are up, nothing of them owed", () => d.settled(), 15_000);
    const gesture = d.runtime.stageGesture;
    // The even grid of four — the lead and the first over the second and
    // the third: the boundary between the rows ends on the one across from
    // either side — a cross.
    const even = shownNow(d, ws);
    expect(even.frame.corners).toEqual([
      {
        across: [
          { before: lead, after: first },
          { before: second, after: third },
        ],
        down: [{ before: first, after: second }],
      },
    ]);
    const [corner] = even.frame.corners;

    // Right past the least size of the column after the boundary across,
    // and down past that of the row after the one down: a release there
    // minimizes both sides, in the deck's order, each once — the lead left.
    const mark = host().tape.length;
    const { corner: tracks } = await pinnedCorner(d, cornerPressOf(ws, team, even, corner));
    expect([tracks.across.after.side, tracks.down.after.side]).toEqual([
      [first, third],
      [second, third],
    ]);
    const travel = { x: tracks.across.after.past, y: tracks.down.after.past };
    const sides = [first, second, third];
    expect(cornerPast(tracks, cornerPoint(tracks, travel))?.side).toEqual(sides);
    await gesture.releaseCorner(travel);
    expect([gesture.getSnapshot(), gesture.held()]).toEqual([null, false]);

    // The machine took the one step its release asked — the shape as it
    // was — and the stage minimized both sides by the same door as
    // Minimize Agent.
    expect(callsOf(host(), "arrangement_ask", mark)).toEqual([{ team, intent: { kind: "gestureMinimized", panes: sides } }]);
    expect(answersTo(host(), "arrangement_ask", mark)).toEqual([{ rev: expect.any(Number), outcome: { kind: "applied", step: { kind: "minimized", panes: sides } } }]);
    await flushed(d);
    expect(d.runtime.deckStore.getSnapshot().viewByWs[ws.id]?.minimized).toEqual(sides);
    expect(shownNow(d, ws).frame.tiles.map(({ pane }) => pane)).toEqual([lead]);
    const plaque = d.runtime.hints.current();
    expect(plaque).toEqual({ kind: "shaped", workspaceId: ws.id, team, step: { kind: "minimized", panes: sides } });
    if (plaque?.kind !== "shaped") throw new Error("no plaque in the hint channel");

    // The plaque's Undo: all three shown again, on the grid where they were.
    expect(await d.runtime.stageActions.undoPlaque(plaque)).toEqual({ kind: "done", outcome: { kind: "undone", unhide: sides } });
    await flushed(d);
    expect(d.runtime.deckStore.getSnapshot().viewByWs[ws.id]?.minimized).toBeUndefined();
    expect(shownNow(d, ws).frame).toEqual(even.frame);
  });
});

/** The display's cell, in CSS px across: 16 px at 2× (`terminals.ts`). */
const CELL_WIDTH = 8;

/** The display's cell, in CSS px down: 32 px at 2× (`terminals.ts`). */
const CELL_HEIGHT = 16;

/** What the program `HOLDING` runs says on its title: a word, how many
 * times its terminal was resized since it started, and its grid as `stty
 * size` tells it — `ready` as it starts, `size` on each resize, `slept`
 * after the sleep each line typed into it starts. Last, how many lines it
 * read by then: a title the terminal had already is not told again, and so
 * no word is that. */
interface Said {
  word: string;
  resized: number;
  grid: Grid;
}

const SAID = /^(ready|size|slept) (\d+) (\d+) (\d+) \d+$/;

/** A program that counts its terminal's resizes, saying each — once what
 * it waits on ends, as a shell runs a trap — and, for each line typed into
 * it, sleeps 0.3 s and says how many it heard by then: longer than a
 * terminal waits for quiet before it resizes (175 ms). */
const HOLDING = String.raw`n=0 k=0
tell() { title "$1 $n $(stty size) $k"; }
trap 'n=$((n+1)); tell size' WINCH
tell ready
while :; do upto 0d >/dev/null; k=$((k+1)); sleep 0.3; tell slept; done`;

/**
 * A divider's hold on the terminals — and a corner's, by the same owner —
 * end to end on the app itself: the page's own terminal surface, held by
 * the gesture's owner, and a program in a hole of it on the stage that
 * says on its title every size its terminal heard. What is waited for is
 * the program's own word and the layouts the page sent on the tape, placed
 * by the display.
 */
describe("a divider's hold on the terminals, on the host", () => {
  const host = useHost();
  let deck: Deck | null = null;
  /** What the scenario put on the test's page. */
  let onPage: HTMLElement | null = null;

  afterEach(() => {
    onPage?.remove();
    onPage = null;
    deck?.dispose();
    deck = null;
  });

  /** What `session`'s program said from `mark` on, in order. */
  function saidFrom(session: SessionId, mark: number): Said[] {
    return heardFrom(host(), mark).flatMap((fact) => {
      if (typeof fact !== "object" || fact === null || !("kind" in fact) || fact.kind !== "title") return [];
      if (!("session" in fact) || fact.session !== session || !("title" in fact) || typeof fact.title !== "string") return [];
      const said = SAID.exec(fact.title);
      return said ? [{ word: said[1], resized: Number(said[2]), grid: { rows: Number(said[3]), cols: Number(said[4]) } }] : [];
    });
  }

  /** What a program's word says of its terminal: how many resizes it
   * heard, and its grid. */
  type Heard = Pick<Said, "resized" | "grid">;

  /** A line typed into `session`'s program, and its word once its sleep is
   * over: how many resizes it heard by then, and its grid. */
  async function word(session: SessionId): Promise<Heard> {
    const mark = host().tape.length;
    await inputTerminal(session, { kind: "text", text: "w", submit: true, by: "person" });
    let said: Said | undefined;
    await host().until("the program said its word after its sleep", () => (said = saidFrom(session, mark).find(({ word }) => word === "slept")) !== undefined, 15_000);
    if (said === undefined) throw new Error("no word");
    return { resized: said.resized, grid: said.grid };
  }

  /** `session`'s program's words, one after another, until one says it
   * heard `resized` resizes; that word. */
  async function heard(session: SessionId, resized: number): Promise<Heard> {
    let said: Heard | null = null;
    await host().until(`the program said it heard ${resized} resizes`, async () => (said = await word(session)).resized >= resized, 15_000);
    if (said === null) throw new Error("no word");
    return said;
  }

  /** The layout the page sent from `mark` on that shows a view at `rect`,
   * holding every terminal's size or not as `held` says, once the display
   * placed it. */
  async function laidAt(mark: number, rect: CssRect, held: boolean): Promise<Laid> {
    let found: Laid | undefined;
    await host().until(
      `a layout ${held ? "held" : "not held"} at ${JSON.stringify(rect)} was placed`,
      () => {
        found = laid(host(), mark).find(({ layout }) => layout.held === held && layout.shown.some((hole) => isDeepStrictEqual(hole.rect, rect)));
        return found !== undefined && displayed(host(), mark).some((call) => call.display === "place" && call.epoch === found?.layout.epoch);
      },
      15_000,
    );
    if (found === undefined) throw new Error("no layout");
    return found;
  }

  /** A team open on the stage — its lead, then a member of each of `roles`
   * — whose agents never start: the stage is measured in no settled
   * window, so their first sizes wait for one and no terminal of theirs is
   * laid out. The one terminal on the page is the program `HOLDING` runs,
   * in a hole of the page's own surface — held by the gesture's owner, as
   * the page starts it — where the lead's tile stands on the stage's grid:
   * the hole's box `box.rect`, as the scenario moves it, its `view`, and
   * the stage's `grid`, where the gesture's lines are written. Ready once
   * the program heard the hole's size — its one resize, as it said it
   * (`pressed`); `end` lets its hole and its session go. */
  async function holdingOn(roles: readonly string[]) {
    const d = (deck = await startDeck(host(), {}, { measured: false }));
    const ws = await d.workspaceUp();
    d.runtime.stageMeasure.set({ area: STAGE, n: null, dock: false });
    const lead = await d.addAgent({ role: "lead" });
    const team = d.pane(lead).team.teamId;
    const members: string[] = [];
    for (const role of roles) members.push(await d.addAgent({ role, team }));
    expect(await d.runtime.stageActions.enterTeam(ws.id, team)).toEqual(DONE);
    const shown = shownNow(d, ws);
    const tile = shown.frame.tiles.find(({ pane }) => pane === lead);
    if (tile === undefined) throw new Error("the lead is on no tile");

    // The page's surface, held by the gesture's owner, as the page starts it.
    const surface = startTerminalSurface(d.runtime.terminals, { phase: d.runtime.windowPhase, measure: d.runtime.stageMeasure, gesture: d.runtime.stageGesture }, d.runtime.hints);
    const launch = await d.leaseLaunch();
    const session = await openSession(paneShell(HOLDING), launch.permit, launch.owner, () => {});
    await host().until("its program is ready", () => saidFrom(session.id, 0).some(({ word }) => word === "ready"), 15_000);
    // The hole where the lead's tile stands on the stage's grid.
    const box: { rect: CssRect } = { rect: { x: 0, y: 0, ...boxOf(tile.hole, STAGE) } };
    const page = (onPage = document.body.appendChild(document.createElement("div")));
    page.style.visibility = "visible";
    const grid = page.appendChild(document.createElement("div"));
    grid.className = "deck__grid";
    const element = grid.appendChild(document.createElement("div"));
    element.getBoundingClientRect = () => new DOMRect(box.rect.x, box.rect.y, box.rect.width, box.rect.height);
    const mark = host().tape.length;
    const hole = surface.hole(element, session.id, NO_CALLS);
    const [{ view }] = (await laidAt(mark, box.rect, false)).layout.shown;
    const pressed = await heard(session.id, 1);
    expect(pressed.resized).toBe(1);
    return {
      d,
      ws,
      team,
      lead,
      members,
      shown,
      session: session.id,
      box,
      view,
      grid,
      pressed,
      async end() {
        hole.release();
        expect(await session.release()).toBe("freed");
      },
    };
  }

  it("holds every terminal's size from a divider's press until its release is written — the hole moved, its program hearing no size — and then gives it one resize, to the hole's size", async () => {
    const { d, ws, team, lead, members, shown, session, box, view, grid, pressed, end } = await holdingOn(["impl-1"]);
    const divider = dividerOf(shown, lead, members[0]);
    const gesture = d.runtime.stageGesture;

    // Pressed: every terminal's size held at once, the hole where it was.
    let mark = host().tape.length;
    gesture.start(pressOf(ws, team, shown, divider));
    await laidAt(mark, box.rect, true);
    expect(laid(host(), mark)[0]?.layout).toMatchObject({ held: true, shown: [{ view, rect: box.rect, clip: null }] });
    const picture = dividerPicture(await pictureOf(host(), d));

    // The cursor away: the gesture's line written on the grid, and the
    // hole, its right edge on that line, wider by the boundary's travel —
    // laid out still held. The program hears no size: its word after its
    // sleep, longer than a terminal waits for quiet, says what it said.
    const point = trackPoint(picture.track, FAR);
    expect(point).toEqual({ by: FAR, way: "after", mark: "free" });
    expect(picture.track.riders).toContainEqual({ pane: lead, edge: "right" });
    mark = host().tape.length;
    box.rect = { ...box.rect, width: box.rect.width + point.by };
    const line = gestureLine(picture.frame, picture.track, point.by);
    grid.style.setProperty(line.name, line.value);
    await laidAt(mark, box.rect, true);
    expect(await word(session)).toEqual(pressed);

    // Released: once its item has ended the hold goes, and the program
    // hears one resize, to the hole's size — five cells wider — and no
    // other after it.
    mark = host().tape.length;
    await gesture.release(FAR);
    expect([gesture.getSnapshot(), gesture.held()]).toEqual([null, false]);
    await laidAt(mark, box.rect, false);
    const released = await heard(session, pressed.resized + 1);
    expect(released).toEqual({ resized: pressed.resized + 1, grid: { rows: pressed.grid.rows, cols: pressed.grid.cols + FAR / CELL_WIDTH } });
    expect(await word(session)).toEqual(released);

    await end();
  });

  it("holds every terminal's size from a corner's press until its release is written — the hole moved by both boundaries, its program hearing no size — and then gives it one resize, to the hole's size", async () => {
    const { d, ws, team, lead, members, shown, session, box, view, grid, pressed, end } = await holdingOn(["impl-1", "impl-2"]);
    // The even grid of three: the boundary between the lead and the first
    // ends on the one over the second — a T, at the lead's corner.
    expect(shown.frame.corners).toEqual([{ across: [{ before: lead, after: members[0] }], down: [{ before: members[0], after: members[1] }] }]);
    const [corner] = shown.frame.corners;
    const gesture = d.runtime.stageGesture;

    // Pressed: every terminal's size held at once, the hole where it was.
    let mark = host().tape.length;
    gesture.startCorner(cornerPressOf(ws, team, shown, corner));
    await laidAt(mark, box.rect, true);
    expect(laid(host(), mark)[0]?.layout).toMatchObject({ held: true, shown: [{ view, rect: box.rect, clip: null }] });
    const picture = cornerPicture(await pictureOf(host(), d));

    // The cursor away across and down: both of the gesture's lines written
    // on the grid, and the hole — its right edge on the one across, its
    // bottom on the one down — wider and taller by their travels, laid out
    // still held. The program hears no size: its word after its sleep says
    // what it said.
    const travel = { x: FAR, y: FAR_DOWN };
    const point = cornerPoint(picture.corner, travel);
    expect(point).toEqual({ across: { by: FAR, way: "after", mark: "free" }, down: { by: FAR_DOWN, way: "after", mark: "free" } });
    expect(picture.corner.across.riders).toContainEqual({ pane: lead, edge: "right" });
    expect(picture.corner.down.riders).toContainEqual({ pane: lead, edge: "bottom" });
    mark = host().tape.length;
    box.rect = { ...box.rect, width: box.rect.width + point.across.by, height: box.rect.height + point.down.by };
    for (const line of [gestureLine(picture.frame, picture.corner.across, point.across.by), gestureLine(picture.frame, picture.corner.down, point.down.by)]) {
      grid.style.setProperty(line.name, line.value);
    }
    await laidAt(mark, box.rect, true);
    expect(await word(session)).toEqual(pressed);

    // Released: once its item has ended the hold goes, and the program
    // hears one resize, to the hole's size — five cells wider, two taller —
    // and no other after it.
    mark = host().tape.length;
    await gesture.releaseCorner(travel);
    expect([gesture.getSnapshot(), gesture.held()]).toEqual([null, false]);
    await laidAt(mark, box.rect, false);
    const released = await heard(session, pressed.resized + 1);
    expect(released).toEqual({
      resized: pressed.resized + 1,
      grid: { rows: pressed.grid.rows + FAR_DOWN / CELL_HEIGHT, cols: pressed.grid.cols + FAR / CELL_WIDTH },
    });
    expect(await word(session)).toEqual(released);

    await end();
  });
});
