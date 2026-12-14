import type { TrackAnswer, TrackFault } from "../ipc/arrangement";
import type { FrameAsk } from "../ipc/generated/arrangement/FrameAsk";
import type { PressAsk } from "../ipc/generated/arrangement/PressAsk";
import type { Pressed } from "../ipc/generated/arrangement/Pressed";
import type { GestureAsk } from "./stageGesture";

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
    before: { pieces: [{ from: 0, at: 0, rate: 1 }], stop: null, least: 50, past: 74, side: ["pane-1"], holders: ["pane-1"] },
    after: { pieces: [{ from: 0, at: 0, rate: 1 }], stop: null, least: 100, past: 124, side: ["pane-2", "pane-3"], holders: ["pane-2"] },
    grids: [],
  };
}

/** The track door as a test of a divider's gesture holds it. */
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
 * The track door for a test of a divider's gesture: it answers each ask
 * with PRESS's track (`trackAt`) of the state `rev` stands at when asked —
 * as the real door reads the machine's published state at once — or with
 * the fault set; `hold` delays only the answer's arrival, as a slow IPC
 * would.
 */
export function trackDoor(): TrackDoor {
  const asked: PressAsk[] = [];
  let held: (() => void)[] | null = null;
  let fault: TrackFault | null = null;
  const double: TrackDoor = {
    door(ask) {
      asked.push(ask);
      const answer: TrackAnswer = fault === null ? { kind: "answered", track: trackAt(double.rev) } : { kind: "fault", fault };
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
