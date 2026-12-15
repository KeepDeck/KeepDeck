import { describe, expect, it } from "vitest";
import type { CornerAsk } from "../../ipc/generated/arrangement/CornerAsk";
import type { CornerTrack } from "../../ipc/generated/arrangement/CornerTrack";
import type { Frame } from "../../ipc/generated/arrangement/Frame";
import type { Track } from "../../ipc/generated/arrangement/Track";
import type { TrackAsk } from "../../ipc/generated/arrangement/TrackAsk";
import type { Way } from "../../ipc/generated/arrangement/Way";
import type { Grid } from "../../ipc/generated/terminal/Grid";
import {
  cornerPast,
  cornerPoint,
  cornerReleaseIntent,
  cornerLit,
  cornerView,
  dividerLit,
  gestureView,
  releaseIntent,
  trackPoint,
  type GestureTile,
  type Travel,
} from "./trackPoint";

/**
 * The divider between lead and the stack of impl over analyst, on a row
 * over reviewer's, as the arrangement's gesture lays its track: the
 * boundary goes across, lead before it, the stack after.
 *
 * Toward the stack the stop holds at 100 px — the boundary stands while
 * the cursor goes on 24 px, then catches it up over 24 more, twice as fast
 * — and impl, the narrower of the two, is at its least size at 300 px: a
 * release minimizes both from 324 px of the cursor's travel. Toward lead
 * the stop was skipped, and lead is at its least size at 200 px.
 */
const AFTER: Way = {
  pieces: [
    { from: 0, at: 0, rate: 1 },
    { from: 100, at: 100, rate: 0 },
    { from: 124, at: 100, rate: 2 },
    { from: 148, at: 148, rate: 1 },
  ],
  stop: 100,
  least: 300,
  past: 324,
  side: ["impl", "analyst"],
  holders: ["impl"],
  equal: [],
};

const BEFORE: Way = {
  pieces: [{ from: 0, at: 0, rate: 1 }],
  stop: null,
  least: 200,
  past: 224,
  side: ["lead"],
  holders: ["lead"],
  equal: [],
};

const grid = (cols: number, rows: number): Grid => ({ cols, rows });

const track: Track = {
  rev: 7,
  axis: "across",
  line: { of: 0.5, px: -3 },
  riders: [
    { pane: "lead", edge: "right" },
    { pane: "impl", edge: "left" },
    { pane: "analyst", edge: "left" },
  ],
  inner: [],
  innerDividers: [],
  moving: [{ before: "lead", after: "impl" }],
  before: BEFORE,
  after: AFTER,
  // Each moving tile's grids over the whole travel, −200 to 300: lead grows
  // toward the stack, which shrinks.
  grids: [
    {
      pane: "lead",
      grids: [
        { from: -200, grid: grid(20, 30) },
        { from: -100, grid: grid(40, 30) },
        { from: 0, grid: grid(60, 30) },
        { from: 100, grid: grid(80, 30) },
        { from: 300, grid: grid(120, 30) },
      ],
    },
    {
      pane: "impl",
      grids: [
        { from: -200, grid: grid(100, 12) },
        { from: 0, grid: grid(60, 12) },
        { from: 100, grid: grid(40, 12) },
        { from: 300, grid: grid(20, 12) },
      ],
    },
    {
      pane: "analyst",
      grids: [
        { from: -200, grid: grid(110, 10) },
        { from: 0, grid: grid(70, 10) },
        { from: 100, grid: grid(50, 10) },
        { from: 300, grid: grid(30, 10) },
      ],
    },
  ],
};

/** A frame of `tiles`, each `[pane, its cells]` — or none counted. Where
 * the tiles stand no test here reads. */
const frameOf = (tiles: [string, Grid | null][]): Frame => ({
  across: [
    { of: 0, px: 0 },
    { of: 1, px: 0 },
  ],
  down: [
    { of: 0, px: 0 },
    { of: 1, px: 0 },
  ],
  tiles: tiles.map(([pane, cells]) => ({
    pane,
    left: { line: 0, px: 0 },
    right: { line: 1, px: 0 },
    top: { line: 0, px: 0 },
    bottom: { line: 1, px: 0 },
    hole: { widthOf: 1, widthPx: 0, heightOf: 1, heightPx: 0 },
    ...(cells === null ? {} : { cells: { grid: cells, whole: true } }),
  })),
  dividers: [],
  corners: [],
  tray: true,
});

/** The frames a release past each way leaves: lead minimized, and the
 * stack minimized — each counted at the stage's area. */
const after = {
  before: frameOf([
    ["impl", grid(171, 12)],
    ["analyst", grid(171, 10)],
    ["reviewer", grid(171, 20)],
  ]),
  after: frameOf([
    ["lead", grid(171, 30)],
    ["reviewer", grid(171, 20)],
  ]),
};

const names: Record<string, string> = { lead: "lead", impl: "impl", analyst: "analyst", reviewer: "reviewer" };
const nameOf = (paneId: string): string | null => names[paneId] ?? null;

/** What each tile says with the cursor `travel` px from the press, by pane. */
const viewAt = (travel: number, on: Track = track): Record<string, Omit<GestureTile, "pane">> =>
  Object.fromEntries(gestureView(on, trackPoint(on, travel), after, nameOf).map(({ pane, ...said }) => [pane, said]));

/** What a tile says with no line under its size, undimmed. */
const quiet = (size: string | null) => ({ text: size ?? "", dim: false });

describe("trackPoint", () => {
  it("stands at the press, on no way, with no travel", () => {
    const point = trackPoint(track, 0);
    expect(point).toEqual({ by: 0, way: null, mark: "free" });
    expect(Object.is(point.by, 0)).toBe(true);
  });

  it("goes toward the part after the divider for a positive travel, before it for a negative one", () => {
    expect(trackPoint(track, 50)).toEqual({ by: 50, way: "after", mark: "free" });
    expect(trackPoint(track, -50)).toEqual({ by: -50, way: "before", mark: "free" });
  });

  it("walks the way's pieces: with the cursor, held at the stop, catching up twice as fast, with the cursor again", () => {
    const by = (travel: number) => trackPoint(track, travel).by;
    expect([0, 50, 99].map(by)).toEqual([0, 50, 99]);
    expect([100, 110, 123].map(by)).toEqual([100, 100, 100]);
    expect([124, 130, 136, 147].map(by)).toEqual([100, 112, 124, 146]);
    expect([148, 200, 299].map(by)).toEqual([148, 200, 299]);
  });

  it("moves the boundary with no jump where one piece gives way to the next", () => {
    const by = (travel: number) => trackPoint(track, travel).by;
    for (const from of AFTER.pieces.map((piece) => piece.from).slice(1)) {
      expect(Math.abs(by(from + 1e-6) - by(from - 1e-6))).toBeLessThan(1e-5);
    }
  });

  it("marks the stop while the stop holds the boundary, and nowhere on a way whose stop was skipped", () => {
    expect([100, 110, 124].map((travel) => trackPoint(track, travel).mark)).toEqual(["stop", "stop", "stop"]);
    expect([99, 125].map((travel) => trackPoint(track, travel).mark)).toEqual(["free", "free"]);
    for (let travel = -1; travel > -BEFORE.past; travel -= 1) {
      expect(trackPoint(track, travel).mark).not.toBe("stop");
    }
  });

  it("clamps the boundary at the side's least size, and marks it there", () => {
    expect(trackPoint(track, 300)).toEqual({ by: 300, way: "after", mark: "least" });
    expect(trackPoint(track, 323)).toEqual({ by: 300, way: "after", mark: "least" });
    expect(trackPoint(track, -200)).toEqual({ by: -200, way: "before", mark: "least" });
    expect(trackPoint(track, -223)).toEqual({ by: -200, way: "before", mark: "least" });
  });

  it("marks a release past the least size from the way's past on, the boundary at the least size", () => {
    expect(trackPoint(track, 324)).toEqual({ by: 300, way: "after", mark: "past" });
    expect(trackPoint(track, 900)).toEqual({ by: 300, way: "after", mark: "past" });
    expect(trackPoint(track, -224)).toEqual({ by: -200, way: "before", mark: "past" });
  });

  it("clamps a catch-up the least size cuts short where it meets it", () => {
    // The stop at 100, the least size at 130: the catch-up meets it at 139.
    const short: Track = {
      ...track,
      after: { ...AFTER, pieces: AFTER.pieces.slice(0, 3), least: 130, past: 163 },
    };
    expect([135, 139, 150, 162].map((travel) => trackPoint(short, travel))).toEqual([
      { by: 122, way: "after", mark: "free" },
      { by: 130, way: "after", mark: "least" },
      { by: 130, way: "after", mark: "least" },
      { by: 130, way: "after", mark: "least" },
    ]);
    expect(trackPoint(short, 163).mark).toBe("past");
  });

  it("goes nowhere toward a side at its least size at the press, and minimizes it past the way's past", () => {
    const pressed: Track = { ...track, before: { ...BEFORE, least: 0, past: 24 } };
    const held = trackPoint(pressed, -5);
    expect(held).toEqual({ by: 0, way: "before", mark: "least" });
    expect(Object.is(held.by, 0)).toBe(true);
    expect(trackPoint(pressed, -24)).toEqual({ by: 0, way: "before", mark: "past" });
  });

  it("is where the cursor is, whatever way it came: going back retraces the way", () => {
    const travels = Array.from({ length: 141 }, (_, k) => k * 2.5 - 1);
    const forth = travels.map((travel) => trackPoint(track, travel));
    const back = [...travels].reverse().map((travel) => trackPoint(track, travel));
    expect(back.reverse()).toEqual(forth);
  });
});

/**
 * The same divider where its split or its pair stands in equal shares, as
 * the arrangement's gesture lays the places: toward the stack at 60 px —
 * pulled in from 48 px of the cursor's travel, twice as fast, standing from
 * 54 to 66, let go by 72 — and at the press itself toward lead, standing
 * until 6 px and let go by 12.
 */
const EQUAL: Track = {
  ...track,
  after: {
    ...AFTER,
    pieces: [
      { from: 0, at: 0, rate: 1 },
      { from: 48, at: 48, rate: 2 },
      { from: 54, at: 60, rate: 0 },
      { from: 66, at: 60, rate: 2 },
      { from: 72, at: 72, rate: 1 },
    ],
    stop: null,
    equal: [60],
  },
  before: {
    ...BEFORE,
    pieces: [
      { from: 0, at: 0, rate: 0 },
      { from: 6, at: 0, rate: 2 },
      { from: 12, at: 12, rate: 1 },
    ],
    equal: [0],
  },
};

describe("a place of equal shares", () => {
  it("marks the boundary equal while it stands at one, and free as it is pulled in and let go", () => {
    expect(trackPoint(EQUAL, 53)).toEqual({ by: 58, way: "after", mark: "free" });
    expect(trackPoint(EQUAL, 54)).toEqual({ by: 60, way: "after", mark: "equal" });
    expect(trackPoint(EQUAL, 65.5)).toEqual({ by: 60, way: "after", mark: "equal" });
    expect(trackPoint(EQUAL, 67)).toEqual({ by: 62, way: "after", mark: "free" });
  });

  it("marks the press equal where either way holds the boundary there, and free where none does", () => {
    expect(trackPoint(EQUAL, 0)).toEqual({ by: 0, way: null, mark: "equal" });
    expect(trackPoint(EQUAL, -5)).toEqual({ by: 0, way: "before", mark: "equal" });
    expect(trackPoint(EQUAL, -7)).toEqual({ by: -2, way: "before", mark: "free" });
    expect(trackPoint(track, 0).mark).toBe("free");
  });

  it("says no line on a tile the way's marks are of there: only its size", () => {
    expect(viewAt(60, EQUAL).impl).toEqual(quiet("60×12"));
  });

  it("lights the lines of the track's axis while the point is equal, and none off it", () => {
    expect(dividerLit(EQUAL, trackPoint(EQUAL, 60))).toEqual({ across: true, down: false });
    expect(dividerLit(EQUAL, trackPoint(EQUAL, 40))).toEqual({ across: false, down: false });
    const down: Track = { ...EQUAL, axis: "down" };
    expect(dividerLit(down, trackPoint(down, 60))).toEqual({ across: false, down: true });
  });

  it("lights each line of a corner by its own point", () => {
    const both: CornerTrack = { ...corner, across: EQUAL, down: { ...EQUAL, axis: "down" } };
    expect(cornerLit(cornerPoint(both, { x: 60, y: 40 }))).toEqual({ across: true, down: false });
    expect(cornerLit(cornerPoint(both, { x: 40, y: 60 }))).toEqual({ across: false, down: true });
    expect(cornerLit(cornerPoint(both, { x: 60, y: 0 }))).toEqual({ across: true, down: true });
  });
});

describe("gestureView", () => {
  it("says something of every tile of the press's picture: the moving ones in the deck's order, then the rest", () => {
    expect(gestureView(track, trackPoint(track, 0), after, nameOf).map((tile) => tile.pane)).toEqual(["lead", "impl", "analyst", "reviewer"]);
    expect(Object.keys(viewAt(330))).toEqual(["lead", "impl", "analyst", "reviewer"]);
  });

  it("sizes each moving tile by its grid where the boundary stands, and leaves a tile that does not move unsized", () => {
    expect(viewAt(0)).toEqual({ lead: quiet("60×30"), impl: quiet("60×12"), analyst: quiet("70×10"), reviewer: quiet(null) });
    expect(viewAt(-150)).toEqual({ lead: quiet("20×30"), impl: quiet("100×12"), analyst: quiet("110×10"), reviewer: quiet(null) });
    expect(viewAt(50)).toEqual({ lead: quiet("60×30"), impl: quiet("60×12"), analyst: quiet("70×10"), reviewer: quiet(null) });
  });

  it("says the stop on each tile it is of, with its own count, and on no other", () => {
    expect(viewAt(110)).toEqual({
      lead: quiet("80×30"),
      impl: { text: "40×12\n40 columns · push to go narrower", dim: false },
      analyst: quiet("50×10"),
      reviewer: quiet(null),
    });
  });

  it("says the least size on each tile it is of, with its own count, on either way", () => {
    expect(viewAt(310)).toEqual({
      lead: quiet("120×30"),
      impl: { text: "20×12\n20 columns · drag on to minimize", dim: false },
      analyst: quiet("30×10"),
      reviewer: quiet(null),
    });
    expect(viewAt(-210).lead).toEqual({ text: "20×30\n20 columns · drag on to minimize", dim: false });
  });

  it("counts the stop and the least size in rows for a boundary going down", () => {
    const down: Track = { ...track, axis: "down" };
    expect(viewAt(110, down).impl.text).toBe("40×12\n12 rows · push to go shorter");
    expect(viewAt(310, down).impl.text).toBe("20×12\n12 rows · drag on to minimize");
  });

  it("dims the side past its least size, says what a release minimizes on its first tile, and sizes those that stay as they would be", () => {
    expect(viewAt(330)).toEqual({
      lead: quiet("171×30"),
      impl: { text: "20×12\nRelease to minimize 2 agents", dim: true },
      analyst: { text: "30×10", dim: true },
      reviewer: quiet("171×20"),
    });
    expect(viewAt(-230)).toEqual({
      lead: { text: "20×30\nRelease to minimize lead", dim: true },
      impl: quiet("171×12"),
      analyst: quiet("171×10"),
      reviewer: quiet("171×20"),
    });
  });

  it("leaves a tile that stays unsized when the frame after did not count it", () => {
    const uncounted = { ...after, after: frameOf([["lead", null], ["reviewer", grid(171, 20)]]) };
    const view = gestureView(track, trackPoint(track, 330), uncounted, nameOf);
    expect(view.find((tile) => tile.pane === "lead")).toEqual({ pane: "lead", ...quiet(null) });
  });

  it("takes back the dimming and the sizes after once the cursor comes back short of the past", () => {
    expect(viewAt(323)).toEqual(viewAt(310));
    expect(Object.values(viewAt(323)).some((tile) => tile.dim)).toBe(false);
  });
});

describe("releaseIntent", () => {
  /** What the press asked the track door. */
  const asked: TrackAsk = {
    frame: { team: "team-1", members: ["lead", "impl", "analyst", "reviewer"], view: { hidden: [], maximized: null } },
    area: { width: 1382, height: 870 },
    between: { before: "lead", after: "impl" },
    alone: false,
  };

  it("minimizes the side of a way released past its least size", () => {
    expect(releaseIntent(track, asked, 324)).toEqual({ kind: "gestureMinimized", panes: ["impl", "analyst"] });
    expect(releaseIntent(track, asked, -224)).toEqual({ kind: "gestureMinimized", panes: ["lead"] });
  });

  it("resizes the divider by the boundary's travel anywhere short of the past", () => {
    expect(releaseIntent(track, asked, 40)).toEqual({ kind: "resize", track: asked, by: 40 });
    expect(releaseIntent(track, asked, 110)).toEqual({ kind: "resize", track: asked, by: 100 });
    expect(releaseIntent(track, asked, 323)).toEqual({ kind: "resize", track: asked, by: 300 });
    expect(releaseIntent(track, asked, -223)).toEqual({ kind: "resize", track: asked, by: -200 });
    expect(releaseIntent(track, asked, 0)).toEqual({ kind: "resize", track: asked, by: 0 });
  });
});

/**
 * The corner where the boundary between impl and analyst, in the stack,
 * starts on the boundary between lead and the stack — a T: the vertical
 * boundary is `track`'s, the horizontal one goes down between impl and
 * analyst, impl before it, analyst after.
 *
 * Toward impl the stop holds at 40 px — the boundary stands while the
 * cursor goes on 24 px, then catches it up over 24 more, twice as fast —
 * and impl is at its least size at 120 px: a release minimizes it from 144
 * px of the cursor's travel. Toward analyst the stop was skipped, and
 * analyst is at its least size at 90 px.
 */
const DOWN: Track = {
  rev: 7,
  axis: "down",
  line: { of: 0.25, px: -3 },
  riders: [
    { pane: "impl", edge: "bottom" },
    { pane: "analyst", edge: "top" },
  ],
  inner: [],
  innerDividers: [],
  moving: [{ before: "impl", after: "analyst" }],
  before: {
    pieces: [
      { from: 0, at: 0, rate: 1 },
      { from: 40, at: 40, rate: 0 },
      { from: 64, at: 40, rate: 2 },
      { from: 88, at: 88, rate: 1 },
    ],
    stop: 40,
    least: 120,
    past: 144,
    side: ["impl"],
    holders: ["impl"],
    equal: [],
  },
  after: { pieces: [{ from: 0, at: 0, rate: 1 }], stop: null, least: 90, past: 114, side: ["analyst"], holders: ["analyst"], equal: [] },
  // impl and analyst over the whole travel, −120 to 90: their rows trade,
  // their columns as at the press.
  grids: [
    {
      pane: "impl",
      grids: [
        { from: -120, grid: grid(60, 4) },
        { from: -40, grid: grid(60, 8) },
        { from: 0, grid: grid(60, 12) },
        { from: 45, grid: grid(60, 15) },
        { from: 90, grid: grid(60, 18) },
      ],
    },
    {
      pane: "analyst",
      grids: [
        { from: -120, grid: grid(70, 18) },
        { from: -40, grid: grid(70, 13) },
        { from: 0, grid: grid(70, 10) },
        { from: 45, grid: grid(70, 7) },
        { from: 90, grid: grid(70, 4) },
      ],
    },
  ],
};

/** The T's tracks, and what a release past each way of each boundary
 * minimizes: lead before the vertical one, the stack after it; impl before
 * the horizontal one, analyst after it — both past, the two sides in the
 * deck's order, each once. */
const corner: CornerTrack = {
  rev: 7,
  across: track,
  down: DOWN,
  past: [
    { across: "before", down: null, side: ["lead"] },
    { across: "after", down: null, side: ["impl", "analyst"] },
    { across: null, down: "before", side: ["impl"] },
    { across: null, down: "after", side: ["analyst"] },
    { across: "before", down: "before", side: ["lead", "impl"] },
    { across: "before", down: "after", side: ["lead", "analyst"] },
    { across: "after", down: "before", side: ["impl", "analyst"] },
    { across: "after", down: "after", side: ["impl", "analyst"] },
  ],
};

/** The press's picture: every member on a tile. */
const shown = frameOf([
  ["lead", null],
  ["impl", null],
  ["analyst", null],
  ["reviewer", null],
]);

/** The frame each entry of `corner.past` leaves, one for each, in its
 * order: every member its side does not hold, each counted at 160 + k
 * columns and 40 + k rows for the entry at k — so a size tells which
 * frame it was read off. */
const cornerAfter = corner.past.map((entry, k) =>
  frameOf(shown.tiles.filter(({ pane }) => !entry.side.includes(pane)).map(({ pane }): [string, Grid] => [pane, grid(160 + k, 40 + k)])),
);

/** What each tile says with the cursor `travel` from the press, by pane. */
const cornerViewAt = (travel: Travel, on: CornerTrack = corner, after: readonly Frame[] = cornerAfter): Record<string, Omit<GestureTile, "pane">> =>
  Object.fromEntries(cornerView(on, cornerPoint(on, travel), shown, after, nameOf).map(({ pane, ...said }) => [pane, said]));

describe("cornerPoint", () => {
  it("looks the travel across up on the vertical boundary's track and the travel down on the horizontal one's, each whatever the other is", () => {
    for (const x of [-230, -210, -50, 0, 50, 110, 310, 330]) {
      for (const y of [-150, -130, -50, 0, 45, 100, 120]) {
        expect(cornerPoint(corner, { x, y })).toEqual({ across: trackPoint(track, x), down: trackPoint(DOWN, y) });
      }
    }
    expect(cornerPoint(corner, { x: 110, y: -50 })).toEqual({
      across: { by: 100, way: "after", mark: "stop" },
      down: { by: -40, way: "before", mark: "stop" },
    });
  });

  it("is where the cursor is on each axis, whatever way it came: going back on either retraces its way", () => {
    const travels = Array.from({ length: 141 }, (_, k): Travel => ({ x: k * 2.5 - 1, y: 60 - k * 1.5 }));
    const forth = travels.map((travel) => cornerPoint(corner, travel));
    const back = [...travels].reverse().map((travel) => cornerPoint(corner, travel));
    expect(back.reverse()).toEqual(forth);
    // Back across alone: the horizontal boundary stays where it is.
    expect(cornerPoint(corner, { x: 330, y: -50 }).down).toEqual(cornerPoint(corner, { x: 20, y: -50 }).down);
  });
});

describe("cornerPast", () => {
  const pastAt = (travel: Travel) => cornerPast(corner, cornerPoint(corner, travel));

  it("is none while neither boundary is past its least size, at it too", () => {
    expect(pastAt({ x: 0, y: 0 })).toBeNull();
    expect(pastAt({ x: 323, y: -143 })).toBeNull();
    expect(pastAt({ x: -223, y: 113 })).toBeNull();
  });

  it("is the entry for the one boundary past, the other on no way of it", () => {
    expect(pastAt({ x: -230, y: 50 })).toBe(corner.past[0]);
    expect(pastAt({ x: 330, y: -130 })).toBe(corner.past[1]);
    expect(pastAt({ x: 0, y: -150 })).toBe(corner.past[2]);
    expect(pastAt({ x: 50, y: 120 })).toBe(corner.past[3]);
  });

  it("is the entry for both ways when both boundaries are past", () => {
    expect(pastAt({ x: -230, y: -150 })).toBe(corner.past[4]);
    expect(pastAt({ x: -230, y: 120 })).toBe(corner.past[5]);
    expect(pastAt({ x: 330, y: -150 })).toBe(corner.past[6]);
    expect(pastAt({ x: 330, y: 120 })).toBe(corner.past[7]);
  });
});

describe("cornerReleaseIntent", () => {
  /** What the press asked the track door. */
  const asked: CornerAsk = {
    frame: { team: "team-1", members: ["lead", "impl", "analyst", "reviewer"], view: { hidden: [], maximized: null } },
    area: { width: 1382, height: 870 },
    across: { before: "lead", after: "impl" },
    down: { before: "impl", after: "analyst" },
    alone: false,
  };

  it("resizes both boundaries, each by its own travel, anywhere short of either past", () => {
    expect(cornerReleaseIntent(corner, asked, { x: 40, y: 30 })).toEqual({ kind: "resizeCorner", corner: asked, by: { across: 40, down: 30 } });
    expect(cornerReleaseIntent(corner, asked, { x: 110, y: -50 })).toEqual({ kind: "resizeCorner", corner: asked, by: { across: 100, down: -40 } });
    expect(cornerReleaseIntent(corner, asked, { x: 323, y: -143 })).toEqual({ kind: "resizeCorner", corner: asked, by: { across: 300, down: -120 } });
    expect(cornerReleaseIntent(corner, asked, { x: 0, y: 0 })).toEqual({ kind: "resizeCorner", corner: asked, by: { across: 0, down: 0 } });
  });

  it("minimizes the side of the one boundary released past its least size", () => {
    expect(cornerReleaseIntent(corner, asked, { x: 330, y: 30 })).toEqual({ kind: "gestureMinimized", panes: ["impl", "analyst"] });
    expect(cornerReleaseIntent(corner, asked, { x: 40, y: 120 })).toEqual({ kind: "gestureMinimized", panes: ["analyst"] });
  });

  it("minimizes both sides, as the corner's entry for both gives them, with both boundaries past", () => {
    expect(cornerReleaseIntent(corner, asked, { x: -230, y: 120 })).toEqual({ kind: "gestureMinimized", panes: ["lead", "analyst"] });
    expect(cornerReleaseIntent(corner, asked, { x: -230, y: -150 })).toEqual({ kind: "gestureMinimized", panes: ["lead", "impl"] });
  });
});

describe("cornerView", () => {
  it("says something of every tile of the picture shown, in the deck's order", () => {
    expect(cornerView(corner, cornerPoint(corner, { x: 0, y: 0 }), shown, cornerAfter, nameOf).map((tile) => tile.pane)).toEqual([
      "lead",
      "impl",
      "analyst",
      "reviewer",
    ]);
  });

  it("sizes a tile both boundaries move by its columns on the vertical one's track and its rows on the horizontal one's, a tile one moves by that one's, and leaves one neither moves unsized", () => {
    expect(cornerViewAt({ x: 0, y: 0 })).toEqual({ lead: quiet("60×30"), impl: quiet("60×12"), analyst: quiet("70×10"), reviewer: quiet(null) });
    expect(cornerViewAt({ x: 150, y: 45 })).toEqual({ lead: quiet("80×30"), impl: quiet("40×15"), analyst: quiet("50×7"), reviewer: quiet(null) });
  });

  it("sizes a tile only the horizontal boundary moves by its grid on that one's track", () => {
    // The T where the vertical boundary ends on the one between the rows:
    // the lower row, reviewer's, only that one moves.
    const free: Way = { pieces: [{ from: 0, at: 0, rate: 1 }], stop: null, least: 200, past: 224, side: [], holders: [], equal: [] };
    const rows: Track = {
      ...DOWN,
      line: { of: 0.5, px: -3 },
      moving: [{ before: "analyst", after: "reviewer" }],
      before: free,
      after: free,
      grids: [
        { pane: "lead", grids: [{ from: 0, grid: grid(60, 30) }, { from: 100, grid: grid(60, 36) }] },
        { pane: "impl", grids: [{ from: 0, grid: grid(60, 12) }, { from: 100, grid: grid(60, 15) }] },
        { pane: "analyst", grids: [{ from: 0, grid: grid(70, 10) }, { from: 100, grid: grid(70, 13) }] },
        { pane: "reviewer", grids: [{ from: 0, grid: grid(171, 20) }, { from: 100, grid: grid(171, 14) }] },
      ],
    };
    expect(cornerViewAt({ x: 150, y: 100 }, { ...corner, down: rows, past: [] })).toEqual({
      lead: quiet("80×36"),
      impl: quiet("40×15"),
      analyst: quiet("50×13"),
      reviewer: quiet("171×14"),
    });
  });

  it("says each boundary's stop on the tiles it is of, each with its own count along its own axis — the columns first on a tile both are of", () => {
    expect(cornerViewAt({ x: 110, y: 0 }).impl).toEqual({ text: "40×12\n40 columns · push to go narrower", dim: false });
    expect(cornerViewAt({ x: 0, y: -50 })).toEqual({
      lead: quiet("60×30"),
      impl: { text: "60×8\n8 rows · push to go shorter", dim: false },
      analyst: quiet("70×13"),
      reviewer: quiet(null),
    });
    expect(cornerViewAt({ x: 110, y: -50 })).toEqual({
      lead: quiet("80×30"),
      impl: { text: "40×8\n40 columns · push to go narrower\n8 rows · push to go shorter", dim: false },
      analyst: quiet("50×13"),
      reviewer: quiet(null),
    });
  });

  it("says each boundary's least size on the tiles it is of, on either way, the columns first on a tile both are of", () => {
    expect(cornerViewAt({ x: 0, y: 100 })).toEqual({
      lead: quiet("60×30"),
      impl: quiet("60×18"),
      analyst: { text: "70×4\n4 rows · drag on to minimize", dim: false },
      reviewer: quiet(null),
    });
    expect(cornerViewAt({ x: 310, y: -130 })).toEqual({
      lead: quiet("120×30"),
      impl: { text: "20×4\n20 columns · drag on to minimize\n4 rows · drag on to minimize", dim: false },
      analyst: quiet("30×18"),
      reviewer: quiet(null),
    });
  });

  it("past one least size, dims that side, says what a release minimizes on its first tile, and sizes those that stay by the frame of its entry", () => {
    expect(cornerViewAt({ x: 330, y: 45 })).toEqual({
      lead: quiet("161×41"),
      impl: { text: "20×15\nRelease to minimize 2 agents", dim: true },
      analyst: { text: "30×7", dim: true },
      reviewer: quiet("161×41"),
    });
    expect(cornerViewAt({ x: 50, y: 120 })).toEqual({
      lead: quiet("163×43"),
      impl: quiet("163×43"),
      analyst: { text: "70×4\nRelease to minimize analyst", dim: true },
      reviewer: quiet("163×43"),
    });
  });

  it("past both least sizes, dims both sides, says what a release minimizes on the first of them, and sizes those that stay by the frame of the entry for both", () => {
    expect(cornerViewAt({ x: -230, y: 120 })).toEqual({
      lead: { text: "20×30\nRelease to minimize 2 agents", dim: true },
      impl: quiet("165×45"),
      analyst: { text: "110×4", dim: true },
      reviewer: quiet("165×45"),
    });
  });

  it("leaves a tile that stays unsized when no frame after was counted for the entry", () => {
    expect(cornerViewAt({ x: 330, y: 45 }, corner, []).lead).toEqual(quiet(null));
  });

  it("takes back a side's dimming once its boundary comes back short of its past, the other's as it stands", () => {
    expect(cornerViewAt({ x: -230, y: 113 })).toEqual({
      lead: { text: "20×30\nRelease to minimize lead", dim: true },
      impl: quiet("160×40"),
      analyst: quiet("160×40"),
      reviewer: quiet("160×40"),
    });
    expect(Object.values(cornerViewAt({ x: -223, y: 113 })).some((tile) => tile.dim)).toBe(false);
  });
});
