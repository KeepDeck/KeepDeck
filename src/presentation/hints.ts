/**
 * The hints the page shows for a while over the deck: what one is about, as
 * codes, what it says, which hint an outcome of a team's shape shows or
 * takes down, what of the person's input takes one down, and how long one
 * stays. The one
 * hint shown and its timer are the hint channel's (app/hintChannel.ts);
 * HintHost draws it.
 */
import { listsPane, type PaneVisibilityView } from "../domain/deck";
import type { Refusal } from "../ipc/generated/arrangement/Refusal";
import type { UndoKind } from "../ipc/generated/arrangement/UndoKind";
import { changeText, frameFaultText, minimizeRefusalText, NO_ANSWER, SHAPE_WORDS, shapeRefusalText, type FrameFaultCode } from "./arrangementWords";
import type { ShapeAsk, ShapeResult } from "./stage/afterShape";
import type { MinimizeRefusal } from "./stage/minimize";
import { standsOnGrid } from "./stage/onStage";

/** A hint the page shows for a while over the deck: what it is about, as
 * codes — a view's action the frames kept back; a team's shape changed,
 * with what its Undo takes back (the plaque); an item of a team's shape the
 * machine refused, with why; one its ask got no answer to; one whose shape
 * stood while the frames kept its view back; or a minimize refused, with
 * why. */
export type Hint =
  | { kind: "stageFailed"; fault: FrameFaultCode }
  | { kind: "shaped"; workspaceId: string; team: string; step: UndoKind }
  | { kind: "shapeRefused"; refusal: Refusal }
  | { kind: "shapeUnanswered" }
  | { kind: "shapeUnshown" }
  | { kind: "visibilityPending" }
  | { kind: "minimizeRefused"; refusal: MinimizeRefusal };

/** The plaque: a team's shape changed, with what its Undo takes back. */
export type Plaque = Extract<Hint, { kind: "shaped" }>;

/** What the plaque's Undo asks of its team's arrangement: Undo, asked from
 * the plaque. */
export const PLAQUE_UNDO: ShapeAsk = { intent: { kind: "undo" }, asker: "plaque" };

/** How long a hint stays, unless another takes its place first. */
export const HINT_SHOWN_MS = 8_000;

/** What a hint says, and its Undo when it has one: its label, and the
 * plaque it takes back. */
export interface HintView {
  text: string;
  undo: { label: string; plaque: Plaque } | null;
}

/** What `hint` says: the plaque its change, with its Undo; any other its
 * words, with no Undo. The plaque is the one hint with an Undo. */
export function hintView(hint: Hint): HintView {
  switch (hint.kind) {
    case "stageFailed":
      return { text: frameFaultText(hint.fault), undo: null };
    case "shaped":
      return {
        text: changeText(hint.step),
        undo: { label: SHAPE_WORDS.plaqueUndo, plaque: hint },
      };
    case "shapeRefused":
      return { text: shapeRefusalText(hint.refusal), undo: null };
    case "shapeUnanswered":
      return { text: NO_ANSWER, undo: null };
    case "visibilityPending":
      return { text: "Waiting for layout confirmation.", undo: null };
    case "shapeUnshown":
      return { text: SHAPE_WORDS.unshown, undo: null };
    case "minimizeRefused":
      return { text: minimizeRefusalText(hint.refusal), undo: null };
  }
}

/** What the end of an item of a team's shape does to the hint over the
 * deck: shows `hint` in place of the one shown; or takes the team's plaque
 * down, if it is the one shown — a step applied with no plaque of its own
 * took the team's one Undo, or an Undo took it back, so that plaque no
 * longer names what its Undo takes back. */
export type ShapeHint = { kind: "show"; hint: Hint } | PlaqueDown;

/** The plaque of `workspaceId`'s `team` taken down (`ShapeHint`). */
export type PlaqueDown = { kind: "plaqueDown"; workspaceId: string; team: string };

/** What the end of an item of `workspaceId`'s `team`'s shape does to the
 * hint over the deck, or nothing: the plaque shown for a shape applied —
 * but a divider's resize and a tile moved by its header, whose change
 * stands under the hand that made it, its Undo in the team's ⋯: each shows
 * none, and takes the team's plaque down, since the team's one Undo is its
 * own now — every step's code decides it here, so a new one does not
 * compile until it does; the refusal shown for one the machine refused
 * after its item was offered; no answer for one whose ask got none. The
 * frames' fault after a shape applied or taken back says the shape changed
 * but is not shown — "nothing changed" would be untrue of it; after a
 * shape unchanged, it says nothing changed, as for any action of the
 * stage's. A shape undone — from the team's ⋯ as from the
 * plaque — takes the team's plaque down: its Undo is spent. The shape
 * unchanged, and the runtime gone, do nothing. */
export function hintOfShape(workspaceId: string, team: string, answer: ShapeResult, view?: PaneVisibilityView): ShapeHint | null {
  switch (answer.kind) {
    case "done": {
      if (answer.outcome.kind === "undone") return { kind: "plaqueDown", workspaceId, team };
      if (answer.outcome.kind !== "applied") return null;
      const step = answer.outcome.step;
      // The person may have shown minimized panes from the tray before acknowledgement.
      if (step.kind === "minimized" && !step.panes.some((pane) => listsPane(view?.minimized, pane) && !standsOnGrid(view, pane))) {
        return { kind: "plaqueDown", workspaceId, team };
      }
      switch (step.kind) {
        case "resized":
        case "moved":
        case "swapped":
          return { kind: "plaqueDown", workspaceId, team };
        case "evenGrid":
        case "leadOthers":
        case "minimized":
          return { kind: "show", hint: { kind: "shaped", workspaceId, team, step } };
      }
    }
    case "refused":
      return { kind: "show", hint: { kind: "shapeRefused", refusal: answer.refusal } };
    case "confirming":
      return { kind: "show", hint: { kind: "visibilityPending" } };
    case "unanswered":
      return { kind: "show", hint: { kind: "shapeUnanswered" } };
    case "failed":
      if (answer.outcome.kind === "unchanged" || answer.outcome.kind === "visibility") {
        return { kind: "show", hint: { kind: "stageFailed", fault: answer.fault } };
      }
      return { kind: "show", hint: { kind: "shapeUnshown" } };
    case "gone":
      return null;
  }
}

/** Whether `end` takes `hint`, the hint shown, down: the plaque of the team
 * whose plaque it takes down goes; another team's, and any other hint,
 * stay. */
export function takenDownByShape(hint: Hint, end: PlaqueDown): boolean {
  return hint.kind === "shaped" && hint.workspaceId === end.workspaceId && hint.team === end.team;
}

/** The person's input a hole hands its agent: a key, Cmd held or not, or
 * text — typed outside a composition, or a composition begun. */
export type PersonInput = { kind: "key"; meta: boolean } | { kind: "text" };

/** Whether `input` reaching an agent takes `hint` down: the plaque goes with
 * any key or text the agent gets but a Cmd chord; no other hint goes with
 * input. */
export function takenDownBy(hint: Hint, input: PersonInput): boolean {
  switch (hint.kind) {
    case "shaped":
      return input.kind === "text" || !input.meta;
    case "stageFailed":
    case "shapeRefused":
    case "shapeUnanswered":
    case "visibilityPending":
    case "shapeUnshown":
    case "minimizeRefused":
      return false;
  }
}
