/**
 * What the stage's layout says: when it does not do what was asked, one
 * sentence per way; why a member may not be minimized; and a team's shape
 * — the items of its ⋯, why one is not offered, what its Undo takes back,
 * its custom-layout mark. The arrangement's machine and the page's doors to
 * it hand over codes, never English; every surface that tells a person of
 * one says these words.
 */
import type { FrameRefusal } from "../ipc/generated/arrangement/FrameRefusal";
import type { Refusal } from "../ipc/generated/arrangement/Refusal";
import type { UndoKind } from "../ipc/generated/arrangement/UndoKind";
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
    case "tooMany":
      return `Works for up to ${counted(refusal.most, "agent")}.`;
  }
}

/** A team's shape, in words: the items of its ⋯, the plaque's Undo, and the
 * mark a custom layout wears on its crumb. */
export const SHAPE_WORDS = {
  evenGrid: "Even grid",
  leadOthers: (name: string) => `${name} + others`,
  undo: "Undo",
  undoOf: (change: string) => `Undo ${change}`,
  /** The lead lead + others is named by when its pane has no name to give —
   * it left the team. */
  noLeadName: "Lead",
  /** Why the shape's items wait: the team's shape is not heard yet, or the
   * machine has not read its shapes' file. */
  notReady: "The layout is not ready yet.",
  mark: { glyph: "◧", tip: "Custom layout" },
  /** A team's shape changed, or was taken back, but the stage's frames
   * did not come: the next one shows it. The code goes to the log. */
  unshown: "The layout changed, but the stage could not show it yet. KeepDeck's log says why.",
  /** The plaque's words before its Undo: "<change> · Undo". */
  plaque: (change: string) => `${change} ·`,
  plaqueUndo: "Undo",
} as const;

/** What a team's Undo takes back, in words — one line for its ⋯'s
 * "Undo <change>" and for the plaque's "<change> · Undo". A pane is named
 * by `nameOf`, or null when there is none to give. */
export function changeText(kind: UndoKind, nameOf: (paneId: string) => string | null): string {
  switch (kind.kind) {
    case "evenGrid":
      return SHAPE_WORDS.evenGrid;
    case "leadOthers":
      return SHAPE_WORDS.leadOthers(nameOf(kind.lead) ?? SHAPE_WORDS.noLeadName);
    case "minimized": {
      const name = kind.panes.length === 1 ? nameOf(kind.panes[0]) : null;
      return `Minimized ${name ?? counted(kind.panes.length, "agent")}`;
    }
    case "resized":
      return "Resized";
  }
}
