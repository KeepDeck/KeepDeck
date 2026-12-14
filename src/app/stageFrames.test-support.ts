import type { arrangementFrame, FrameAnswer, FrameFault } from "../ipc/arrangement";
import type { Edge } from "../ipc/generated/arrangement/Edge";
import type { Frame } from "../ipc/generated/arrangement/Frame";
import type { FrameAsk } from "../ipc/generated/arrangement/FrameAsk";
import type { Line } from "../ipc/generated/arrangement/Line";
import type { HoleForm } from "../ipc/generated/terminal/HoleForm";

/** An axis's own two lines: the box's start, then its end. */
const box = (): Line[] => [
  { of: 0, px: 0 },
  { of: 1, px: 0 },
];
const start = (): Edge => ({ line: 0, px: 0 });
const end = (): Edge => ({ line: 1, px: 0 });
/** A hole of the stage's whole area. */
const whole = (): HoleForm => ({ widthOf: 1, widthPx: 0, heightOf: 1, heightPx: 0 });

/**
 * The frame the test door answers `ask` with: a tile for each member the
 * stage shows — the maximized member alone, else the members not hidden, in
 * the deck's order — every edge on the box's own lines, its hole the
 * stage's whole area, no divider between them, and the tray standing while
 * a member is off the tiles. A maximized pane that is no member shows
 * nothing alone, as the crate has it.
 *
 * Where a tile lies is the arrangement crate's to say, and its tests hold it
 * there (crates/arrangement/impl); this double says only who is on a tile.
 */
export function shownFrame(ask: FrameAsk): Frame {
  const { hidden, maximized } = ask.view;
  const shown =
    maximized !== null && ask.members.includes(maximized)
      ? [maximized]
      : ask.members.filter((pane) => !hidden.includes(pane));
  return {
    across: box(),
    down: box(),
    tiles: shown.map((pane) => ({ pane, left: start(), right: end(), top: start(), bottom: end(), hole: whole() })),
    dividers: [],
    corners: [],
    tray: shown.length < ask.members.length,
  };
}

/** The frame door as a test of a page owner holds it. */
export interface FrameDoor {
  /** The door, as `arrangementFrame` is one. */
  readonly door: typeof arrangementFrame;
  /** The asks of each call, in the order called. */
  readonly calls: readonly (readonly FrameAsk[])[];
  /** The `rev` an answer carries — the machine's state it was laid on. */
  rev: number;
  /** Hold the answers from now on, until `release`. */
  hold(): void;
  /** Give the held answers, in the order asked, and hold no more. */
  release(): void;
  /** Give the held answers, in the order asked, and go on holding: a call
   * asked after waits for the next give, never answered on its own. */
  give(): void;
  /** Answer the next call with `fault`, once. */
  fail(fault: FrameFault): void;
}

/**
 * The frame door for a page owner's test: it answers each call with a frame
 * per ask (shownFrame), in the order asked, at `rev`. An answer is made when
 * asked, as the real door reads the machine's published state at once;
 * `hold` delays only its arrival, as a slow IPC would.
 */
export function frameDoor(): FrameDoor {
  const calls: FrameAsk[][] = [];
  let held: (() => void)[] | null = null;
  let fault: FrameFault | null = null;
  const double: FrameDoor = {
    door: (asks) => {
      calls.push([...asks]);
      const answer: FrameAnswer =
        fault === null ? { kind: "framed", framed: { rev: double.rev, frames: asks.map(shownFrame) } } : { kind: "fault", fault };
      fault = null;
      if (held === null) return Promise.resolve(answer);
      const queue = held;
      return new Promise((resolve) => queue.push(() => resolve(answer)));
    },
    calls,
    rev: 1,
    hold: () => {
      held ??= [];
    },
    release: () => {
      const queue = held ?? [];
      held = null;
      for (const give of queue) give();
    },
    give: () => {
      const queue = held ?? [];
      held = [];
      for (const give of queue) give();
    },
    fail: (next) => {
      fault = next;
    },
  };
  return double;
}
