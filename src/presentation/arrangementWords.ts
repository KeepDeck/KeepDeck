/**
 * What the stage's layout says: when it does not do what was asked, one
 * sentence per way; why a member may not be minimized; and a team's shape
 * — the items of its ⋯, why one is not offered, what its Undo takes back,
 * its custom-layout mark; a divider — its hint, and what its gesture says
 * on the tiles; a corner's hint; and what a tile moved by its header says
 * on the tiles it lays anew, and on the target it has no room on. The arrangement's machine and the
 * page's doors to it hand over codes, never English; every surface that
 * tells a person of one says these words.
 */
import type { Axis } from "../ipc/generated/arrangement/Axis";
import type { FrameRefusal } from "../ipc/generated/arrangement/FrameRefusal";
import type { StorageIssue } from "../ipc/generated/arrangement/StorageIssue";
import type { Refusal } from "../ipc/generated/arrangement/Refusal";
import type { UndoKind } from "../ipc/generated/arrangement/UndoKind";
import type { Grid } from "../ipc/generated/terminal/Grid";
import { counted } from "./countWords";
import type { MinimizeRefusal } from "./stage/minimize";

/** Why no frames came, as the code these words read: the frame door's
 * refusal, by its code, or no answer from the door at all. Presentation does
 * not import the door's own FrameFault (ipc/arrangement.ts); the app hands
 * that over as this, and the compiler holds it to this shape there. */
export type FrameFaultCode = { kind: "refused"; why: FrameRefusal } | { kind: "unreachable" };

/** The door's refusals, each in its own words — keyed by every code the door
 * has, so a new code from Rust does not compile until it is worded. */
const REFUSED: Record<FrameRefusal["kind"], string> = {
  noChrome: "Nothing changed — the layout is not ready yet. Try again in a moment.",
};

/** What the layout says when a door of it did not answer — its frames, or
 * an item of a team's ⋯. The code itself goes to the log, so it points
 * there. */
export const NO_ANSWER = "Nothing changed — the layout did not answer. KeepDeck's log says why.";

/** What the stage's layout says when its frames do not come — one sentence
 * per way: the door's refusal, by its code, and no answer at all. */
export function frameFaultText(fault: FrameFaultCode): string {
  switch (fault.kind) {
    case "refused":
      return REFUSED[fault.why.kind];
    case "unreachable":
      return NO_ANSWER;
  }
}

const STORAGE_WARNINGS: Record<StorageIssue["kind"], string> = {
  retryingRead: "Using a temporary grid. Layout editing will resume when KeepDeck can read your saved layouts.",
  newer: "Your layouts were saved by a newer version of KeepDeck. Layout changes will last only for this session.",
  quarantineFailed: "KeepDeck couldn’t move the damaged layout file aside. Layout changes will last only for this session.",
  retryingWrite: "Layout changes haven’t been saved yet. KeepDeck is retrying.",
};

export function storageWarning(issue?: StorageIssue): string | null {
  return issue ? STORAGE_WARNINGS[issue.kind] : null;
}

/** Why a member may not be minimized, by the rule's code — one sentence
 * for its header menu's greyed item and for the hint a refused minimize
 * shows. */
export function minimizeRefusalText(refusal: MinimizeRefusal): string {
  switch (refusal.kind) {
    case "lastVisible":
      return "Can't minimize the last agent on the stage.";
  }
}

/** Why an item of a team's ⋯ is not offered, or was refused, by the
 * machine's code — every code it has, so a new one from Rust does not
 * compile until it is worded. A bound lead + others holds is the one the
 * code carries: the words name no number of their own. */
export function shapeRefusalText(refusal: Refusal): string {
  switch (refusal.kind) {
    case "notRead":
      return SHAPE_WORDS.notReady;
    case "alreadyEven":
      return "Already an even grid";
    case "nothingToUndo":
      return "Nothing to undo";
    case "noLead":
      return "This team has no lead.";
    case "tooFew":
      return `Needs ${counted(refusal.least, "agent")} or more.`;
    case "noRoom":
      return MOVE_WORDS.noRoom;
    case "pairGone":
      return "That agent is no longer on this team's grid.";
  }
}

/** A team's shape, in words: the items of its ⋯, the plaque's Undo, and the
 * mark a custom layout wears on its crumb. */
export const SHAPE_WORDS = {
  evenGrid: "Even grid",
  /** The team laid around one pane — one tile large, the others beside it —
   * named for the layout, never by a pane or a role. */
  leadOthers: "Focus",
  /** Members minimized — never named: a pane's name may be its terminal's
   * title. */
  minimized: "Minimized",
  /** A divider or a corner dragged or double-clicked. */
  resized: "Resized",
  /** A tile moved by its header beside another. */
  moved: "Moved",
  /** A tile moved by its header to trade places with another. */
  swapped: "Swapped",
  undo: "Undo",
  undoOf: (change: string) => `Undo ${change}`,
  /** Why the shape's items wait: the team's shape is not heard yet, or the
   * machine has not read its shapes' file. */
  notReady: "The layout is not ready yet.",
  mark: { glyph: "◧", tip: "Custom layout" },
  /** A team's shape changed, or was taken back, but the stage's frames
   * did not come: the next one shows it. The code goes to the log. */
  unshown: "The layout changed, but the stage could not show it yet. KeepDeck's log says why.",
  /** The plaque's Undo, after the change it takes back. */
  plaqueUndo: "Undo",
} as const;

/** What a team's Undo takes back, in words — one line for its ⋯'s
 * "Undo <change>" and for the plaque's "<change>", its Undo after it. It
 * names no pane: a pane's name may be its terminal's title. */
export function changeText(kind: UndoKind): string {
  switch (kind.kind) {
    case "evenGrid":
      return SHAPE_WORDS.evenGrid;
    case "leadOthers":
      return SHAPE_WORDS.leadOthers;
    case "minimized":
      return SHAPE_WORDS.minimized;
    case "resized":
      return SHAPE_WORDS.resized;
    case "moved":
      return SHAPE_WORDS.moved;
    case "swapped":
      return SHAPE_WORDS.swapped;
  }
}

/** What a tile moved by its header says: each tile a release lays anew,
 * where it lands, by its name and the grid it holds there — "impl-2
 * 33×15"; on a target where a half would fall under its least size, that a
 * release there has no room — the words the machine's refusal of such a
 * release says too. */
export const MOVE_WORDS = {
  landed: (name: string, grid: Grid) => `${name} ${gridText(grid)}`,
  noRoom: "No room",
} as const;

/** What a divider says: the hint its handle gives — one short line, what
 * a drag does not show: the drag itself, and the least size it minimizes
 * past, its gesture says on the tiles (the functions after it). */
export const DIVIDER_WORDS = {
  hint: "Double-click: equal · ⌥-drag: this segment only",
} as const;

/** What a corner says: the hint its handle gives. Its gesture says on the
 * tiles what a divider's does, for each of its two boundaries. */
export const CORNER_WORDS = {
  hint: "Double-click: equal · ⌥-drag: these segments only",
} as const;

/** What a split's axis counts a tile's size in: columns across, rows down. */
const UNIT: Record<Axis, string> = { across: "column", down: "row" };

/** What the stop on a split's axis says a push does: narrower across,
 * shorter down. */
const PUSH: Record<Axis, string> = { across: "push to go narrower", down: "push to go shorter" };

/** A tile's grid, as its label shows it while a divider is dragged:
 * "130×52". */
export function gridText(grid: Grid): string {
  return `${String(grid.cols)}×${String(grid.rows)}`;
}

/** The line a tile the stop holds says, `n` of its cells along the split's
 * `axis`: "40 columns · push to go narrower". */
export function stopText(axis: Axis, n: number): string {
  return `${counted(n, UNIT[axis])} · ${PUSH[axis]}`;
}

/** The line a tile at its least size says, `n` of its cells along the
 * split's `axis`: "20 columns · drag on to minimize". */
export function leastText(axis: Axis, n: number): string {
  return `${counted(n, UNIT[axis])} · drag on to minimize`;
}

/** Members as one line names them: the one by its name, else — many, or one
 * with no name to give — by how many. A pane is named by `nameOf`. */
function membersText(panes: readonly string[], nameOf: (paneId: string) => string | null): string {
  const name = panes.length === 1 ? nameOf(panes[0]) : null;
  return name ?? counted(panes.length, "agent");
}

/** What a release past the least size minimizes, `panes` — the one by its
 * name, else by how many: "Release to minimize analyst", "Release to
 * minimize 4 agents". A pane is named by `nameOf`, or null when there is
 * none to give. */
export function pastText(panes: readonly string[], nameOf: (paneId: string) => string | null): string {
  return `Release to minimize ${membersText(panes, nameOf)}`;
}
