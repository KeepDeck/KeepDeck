/**
 * The keyboard after a tile moved by its header: the tile moved takes it,
 * wherever it was before — the person's hands are on what they just moved.
 * The machine says which tile moved (its step's `pane`); this decides the
 * keyboard around it, and the stage's writer takes the step.
 */
import type { Outcome } from "../../ipc/generated/arrangement/Outcome";
import type { ShapeResult } from "./afterShape";
import type { UnhideSteps } from "./unhide";

/** The step the keyboard is given by: a pane selected. */
export type MoveSteps = Pick<UnhideSteps, "selectPane">;

/** The tile `outcome` moved by its header: the one a move or a swap the
 * machine applied names. Any other outcome — refused, unchanged, undone,
 * another change — moved none. */
function movedBy(outcome: Outcome): string | null {
  if (outcome.kind !== "applied") return null;
  switch (outcome.step.kind) {
    case "moved":
    case "swapped":
      return outcome.step.pane;
    case "evenGrid":
    case "leadOthers":
    case "minimized":
    case "resized":
      return null;
  }
}

/** After `outcome`: the tile a move or a swap moved is selected, so the
 * keyboard goes there; any other outcome leaves the keyboard where it is. */
export function afterMoveOn(steps: MoveSteps, workspaceId: string, outcome: Outcome): void {
  const pane = movedBy(outcome);
  if (pane !== null) steps.selectPane(workspaceId, pane);
}

/** The tile that asks for the keyboard once a move's release has ended as
 * `result` says — none when it asked nothing. The tile moved, selected by
 * `afterMoveOn`, asks again once that is written: a selection that stays
 * the same gives no keyboard back to a tile already selected whose
 * keyboard went elsewhere — the grid's padding clicked. Nothing written,
 * nothing asked. */
export function keyboardAfterMove(result: ShapeResult | null): string | null {
  return result?.kind === "done" ? movedBy(result.outcome) : null;
}
