import type { TrackAnswer, TrackFault, ZonesAnswer, ZonesFault } from "../ipc/arrangement";
import type { BoxRect } from "../ipc/generated/arrangement/BoxRect";
import type { FrameAsk } from "../ipc/generated/arrangement/FrameAsk";
import type { PressAsk } from "../ipc/generated/arrangement/PressAsk";
import type { Pressed } from "../ipc/generated/arrangement/Pressed";
import type { Zones } from "../ipc/generated/arrangement/Zones";
import type { ZonesAsk } from "../ipc/generated/arrangement/ZonesAsk";
import { shownFrame } from "./stageFrames.test-support";
import type { CornerGestureAsk, GestureAsk, MoveGestureAsk } from "./stageGesture";

/** Team-1 of pane-1, pane-2 and pane-3, every one on its grid. */
export const GESTURE_TEAM: FrameAsk = { team: "team-1", members: ["pane-1", "pane-2", "pane-3"], view: { hidden: [], maximized: null } };

/** The divider between pane-1 and pane-2 of GESTURE_TEAM, pressed on
 * ws-1's stage. */
export const PRESS: GestureAsk = { workspaceId: "ws-1", team: "team-1", ask: GESTURE_TEAM, between: { before: "pane-1", after: "pane-2" }, alone: false };

/** What the track door answers a divider's press with: its track. */
export type DividerTrack = Extract<Pressed, { kind: "divider" }>;

/**
 * PRESS's track as the arrangement's gesture lays it from the machine's
 * state `rev`, as the track door answers it: pane-1 before the boundary,
 * the stack of pane-2 over pane-3 after it. The boundary follows the
 * cursor with no stop either way: toward pane-1 to its least size at 50 px,
 * a release past 74 px minimizing it; toward the stack to 100 px, where
 * pane-2 is at its least size, a release past 124 px minimizing both.
 */
export function trackAt(rev: number): DividerTrack {
  return {
    kind: "divider",
    rev,
    axis: "across",
    line: { of: 0.5, px: -3 },
    riders: [
      { pane: "pane-1", edge: "right" },
      { pane: "pane-2", edge: "left" },
      { pane: "pane-3", edge: "left" },
    ],
    inner: [],
    innerDividers: [],
    moving: [PRESS.between],
    before: { pieces: [{ from: 0, at: 0, rate: 1 }], stop: null, least: 50, past: 74, side: ["pane-1"], holders: ["pane-1"], equal: [] },
    after: { pieces: [{ from: 0, at: 0, rate: 1 }], stop: null, least: 100, past: 124, side: ["pane-2", "pane-3"], holders: ["pane-2"], equal: [] },
    grids: [],
  };
}

/** The corner where the boundary between pane-2 over pane-3 ends on the
 * one between pane-1 and that stack — a T — of GESTURE_TEAM, pressed on
 * ws-1's stage. */
export const CORNER_PRESS: CornerGestureAsk = {
  workspaceId: "ws-1",
  team: "team-1",
  ask: GESTURE_TEAM,
  corner: { across: [PRESS.between], down: [{ before: "pane-2", after: "pane-3" }] },
  alone: false,
};

/** What the track door answers a corner's press with: its two tracks. */
export type CornerTracks = Extract<Pressed, { kind: "corner" }>;

/**
 * CORNER_PRESS's tracks as the arrangement's gesture lays them from the
 * machine's state `rev`, as the track door answers them: the vertical
 * boundary's is PRESS's (`trackAt`); the horizontal one, pane-2 over
 * pane-3, follows the cursor with no stop either way, to either one's
 * least size at 40 px, a release past 64 px minimizing it. What a release
 * past either least size minimizes, for each way each may be past: the
 * sides of those ways, in the deck's order, each once.
 */
export function cornerAt(rev: number): CornerTracks {
  const { kind, ...across } = trackAt(rev);
  const free = [{ from: 0, at: 0, rate: 1 }];
  return {
    kind: "corner",
    rev,
    across,
    down: {
      rev,
      axis: "down",
      line: { of: 0.5, px: -3 },
      riders: [
        { pane: "pane-2", edge: "bottom" },
        { pane: "pane-3", edge: "top" },
      ],
      inner: [],
      innerDividers: [],
      moving: CORNER_PRESS.corner.down,
      before: { pieces: free, stop: null, least: 40, past: 64, side: ["pane-2"], holders: ["pane-2"], equal: [] },
      after: { pieces: free, stop: null, least: 40, past: 64, side: ["pane-3"], holders: ["pane-3"], equal: [] },
      grids: [],
    },
    past: [
      { across: "before", down: null, side: ["pane-1"] },
      { across: "after", down: null, side: ["pane-2", "pane-3"] },
      { across: null, down: "before", side: ["pane-2"] },
      { across: null, down: "after", side: ["pane-3"] },
      { across: "before", down: "before", side: ["pane-1", "pane-2"] },
      { across: "before", down: "after", side: ["pane-1", "pane-3"] },
      { across: "after", down: "before", side: ["pane-2", "pane-3"] },
      { across: "after", down: "after", side: ["pane-2", "pane-3"] },
    ],
  };
}

/** The track door as a test of a gesture holds it. */
export interface TrackDoor {
  /** The door, as `arrangementTrack` is one. */
  readonly door: (ask: PressAsk) => Promise<TrackAnswer>;
  /** Each ask, in the order asked. */
  readonly asked: readonly PressAsk[];
  /** The machine's state the track of an answer is laid from. */
  rev: number;
  /** Hold the answers from now on, until `release`. */
  hold(): void;
  /** Give the held answers, in the order asked, and hold no more. */
  release(): void;
  /** Answer the next ask with `fault`, once. */
  fail(fault: TrackFault): void;
}

/**
 * The track door for a test of a gesture: it answers each ask with what
 * the press rides, of the kind asked — a divider's, PRESS's track
 * (`trackAt`); a corner's, CORNER_PRESS's two (`cornerAt`) — of the state
 * `rev` stands at when asked — as the real door reads the machine's
 * published state at once — or with the fault set; `hold` delays only the
 * answer's arrival, as a slow IPC would.
 */
export function trackDoor(): TrackDoor {
  const asked: PressAsk[] = [];
  let held: (() => void)[] | null = null;
  let fault: TrackFault | null = null;
  const double: TrackDoor = {
    door(ask) {
      asked.push(ask);
      const track = ask.kind === "divider" ? trackAt(double.rev) : cornerAt(double.rev);
      const answer: TrackAnswer = fault === null ? { kind: "answered", track } : { kind: "fault", fault };
      fault = null;
      if (held === null) return Promise.resolve(answer);
      const queue = held;
      return new Promise((resolve) => queue.push(() => resolve(answer)));
    },
    asked,
    rev: 1,
    hold() {
      held ??= [];
    },
    release() {
      const queue = held ?? [];
      held = null;
      for (const give of queue) give();
    },
    fail(next) {
      fault = next;
    },
  };
  return double;
}

/** pane-3 of GESTURE_TEAM pressed by its header to be moved, on ws-1's
 * stage. */
export const MOVE_PRESS: MoveGestureAsk = { workspaceId: "ws-1", team: "team-1", ask: GESTURE_TEAM, source: "pane-3" };

const rect = (left: number, top: number, right: number, bottom: number): BoxRect => ({ left, top, right, bottom });

/**
 * MOVE_PRESS's zones as the zones door answers them: GESTURE_TEAM in a
 * grid's box of 1000×600 — pane-1 on its left half, pane-2 over pane-3 on
 * its right — written out, not counted: where a zone lies and what a
 * release there lands are the arrangement's (crates/arrangement/impl, the
 * zones tests). On pane-1, its header and centre swap the two, its right
 * strip stands pane-3 beside it, its left strip has no room, and its strips
 * above and below stay. On pane-2, its header and centre swap the two, and
 * each strip stays.
 */
export const ZONES: Zones = {
  frame: shownFrame(GESTURE_TEAM),
  source: "pane-3",
  sourceTile: rect(500, 300, 1000, 600),
  targets: [
    {
      pane: "pane-1",
      tile: rect(0, 0, 500, 600),
      zones: [
        {
          how: "swap",
          rects: [rect(0, 0, 500, 29), rect(33, 61, 467, 567)],
          lands: {
            kind: "moves",
            tiles: [
              { pane: "pane-1", rect: rect(500, 300, 1000, 600), grid: { cols: 61, rows: 17 } },
              { pane: "pane-3", rect: rect(0, 0, 500, 600), grid: { cols: 61, rows: 35 } },
            ],
          },
        },
        { how: "left", rects: [rect(0, 29, 33, 600)], lands: { kind: "noRoom" } },
        {
          how: "right",
          rects: [rect(467, 29, 500, 600)],
          lands: {
            kind: "moves",
            tiles: [
              { pane: "pane-1", rect: rect(0, 0, 247, 600), grid: { cols: 29, rows: 35 } },
              { pane: "pane-2", rect: rect(500, 0, 1000, 600), grid: { cols: 61, rows: 35 } },
              { pane: "pane-3", rect: rect(253, 0, 500, 600), grid: { cols: 29, rows: 35 } },
            ],
          },
        },
        { how: "above", rects: [rect(33, 29, 467, 61)], lands: { kind: "stays" } },
        { how: "below", rects: [rect(33, 567, 467, 600)], lands: { kind: "stays" } },
      ],
    },
    {
      pane: "pane-2",
      tile: rect(500, 0, 1000, 300),
      zones: [
        {
          how: "swap",
          rects: [rect(500, 0, 1000, 29), rect(533, 61, 967, 267)],
          lands: {
            kind: "moves",
            tiles: [
              { pane: "pane-2", rect: rect(500, 300, 1000, 600), grid: { cols: 61, rows: 17 } },
              { pane: "pane-3", rect: rect(500, 0, 1000, 300), grid: { cols: 61, rows: 17 } },
            ],
          },
        },
        { how: "left", rects: [rect(500, 29, 533, 300)], lands: { kind: "stays" } },
        { how: "right", rects: [rect(967, 29, 1000, 300)], lands: { kind: "stays" } },
        { how: "above", rects: [rect(533, 29, 967, 61)], lands: { kind: "stays" } },
        { how: "below", rects: [rect(533, 267, 967, 300)], lands: { kind: "stays" } },
      ],
    },
  ],
};

/** The zones door as a test of a move holds it. */
export interface ZonesDoor {
  /** The door, as `arrangementZones` is one. */
  readonly door: (ask: ZonesAsk) => Promise<ZonesAnswer>;
  /** Each ask, in the order asked. */
  readonly asked: readonly ZonesAsk[];
  /** Hold the answers from now on, until `release`. */
  hold(): void;
  /** Give the held answers, in the order asked, and hold no more. */
  release(): void;
  /** Answer the next ask with `fault`, once. */
  fail(fault: ZonesFault): void;
}

/**
 * The zones door for a test of a move: it answers each ask with ZONES, or
 * with the fault set; `hold` delays only the answer's arrival, as a slow
 * IPC would.
 */
export function zonesDoor(): ZonesDoor {
  const asked: ZonesAsk[] = [];
  let held: (() => void)[] | null = null;
  let fault: ZonesFault | null = null;
  return {
    door(ask) {
      asked.push(ask);
      const answer: ZonesAnswer = fault === null ? { kind: "zones", zones: ZONES } : { kind: "fault", fault };
      fault = null;
      if (held === null) return Promise.resolve(answer);
      const queue = held;
      return new Promise((resolve) => queue.push(() => resolve(answer)));
    },
    asked,
    hold() {
      held ??= [];
    },
    release() {
      const queue = held ?? [];
      held = null;
      for (const give of queue) give();
    },
    fail(next) {
      fault = next;
    },
  };
}
