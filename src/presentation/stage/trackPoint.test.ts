import { describe, expect, it } from "vitest";
import type { Frame } from "../../ipc/generated/arrangement/Frame";
import type { Track } from "../../ipc/generated/arrangement/Track";
import type { TrackAsk } from "../../ipc/generated/arrangement/TrackAsk";
import type { Way } from "../../ipc/generated/arrangement/Way";
import type { Grid } from "../../ipc/generated/terminal/Grid";
import { gestureView, releaseIntent, trackPoint, type GestureTile } from "./trackPoint";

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
};

const BEFORE: Way = {
  pieces: [{ from: 0, at: 0, rate: 1 }],
  stop: null,
  least: 200,
  past: 224,
  side: ["lead"],
  holders: ["lead"],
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
