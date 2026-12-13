/**
 * The hints the page shows for a while over the deck: what one is about, as
 * codes, what it says, which hint an outcome of a team's shape shows, what
 * of the person's input takes one down, and how long one stays. The one
 * hint shown and its timer are the hint channel's (app/hintChannel.ts);
 * HintHost draws it.
 */
import type { Refusal } from "../ipc/generated/arrangement/Refusal";
import type { UndoKind } from "../ipc/generated/arrangement/UndoKind";
import { changeText, frameFaultText, NO_ANSWER, SHAPE_WORDS, shapeRefusalText, type FrameFaultCode } from "./arrangementWords";
import type { ShapeResult } from "./stage/afterShape";

/** A hint the page shows for a while over the deck: what it is about, as
 * codes — a view's action the frames kept back; a team's shape changed,
 * with what its Undo takes back (the plaque); an item of a team's shape the
 * machine refused, with why; or one its ask got no answer to. */
export type Hint =
  | { kind: "stageFailed"; fault: FrameFaultCode }
  | { kind: "shaped"; workspaceId: string; team: string; step: UndoKind }
  | { kind: "shapeRefused"; refusal: Refusal }
  | { kind: "shapeUnanswered" };

/** How long a hint stays, unless another takes its place first. */
export const HINT_SHOWN_MS = 8_000;

/** What a hint says, and the label of its Undo when it has one — the
 * plaque's. */
export interface HintView {
  text: string;
  undo: string | null;
}

/** What `hint` says: the plaque its change, by the names `nameOf` gives a
 * pane of a workspace — null for none — with its Undo; any other its words,
 * with no Undo. */
export function hintView(hint: Hint, nameOf: (workspaceId: string, paneId: string) => string | null): HintView {
  switch (hint.kind) {
    case "stageFailed":
      return { text: frameFaultText(hint.fault), undo: null };
    case "shaped":
      return { text: changeText(hint.step, (paneId) => nameOf(hint.workspaceId, paneId)), undo: SHAPE_WORDS.plaqueUndo };
    case "shapeRefused":
      return { text: shapeRefusalText(hint.refusal), undo: null };
    case "shapeUnanswered":
      return { text: NO_ANSWER, undo: null };
  }
}

/** The hint an item of `workspaceId`'s `team`'s shape ends in, or none: the
 * plaque for a shape applied; the refusal for one the machine refused after
 * its item was offered; no answer for one that got none — from its ask, or
 * from the frame door, whose no answer reads the same. The frame door's
 * refusal the stage's writer has said already, as for any of its actions;
 * the shape unchanged or undone, and the runtime gone, say nothing. */
export function hintOfShape(workspaceId: string, team: string, answer: ShapeResult): Hint | null {
  switch (answer.kind) {
    case "done":
      return answer.outcome.kind === "applied" ? { kind: "shaped", workspaceId, team, step: answer.outcome.step } : null;
    case "refused":
      return { kind: "shapeRefused", refusal: answer.refusal };
    case "failed":
      return answer.fault.kind === "unreachable" ? { kind: "shapeUnanswered" } : null;
    case "gone":
      return null;
  }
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
      return false;
  }
}
