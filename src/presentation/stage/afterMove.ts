/**
 * The keyboard after a tile moved by its header: the tile moved takes it,
 * wherever it was before — the person's hands are on what they just moved.
 * The machine says which tile moved (its step's `pane`); this decides the
 * keyboard around it, and the stage's writer takes the step.
 */
import type { Outcome } from "../../ipc/generated/arrangement/Outcome";
import type { UnhideSteps } from "./unhide";

/** The step the keyboard is given by: a pane selected. */
export type MoveSteps = Pick<UnhideSteps, "selectPane">;

/** After `outcome`: a move or a swap the machine applied selects the tile
 * it moved, so the keyboard goes there. Any other outcome — refused,
 * unchanged, undone, another change — leaves the keyboard where it is. */
export function afterMoveOn(steps: MoveSteps, workspaceId: string, outcome: Outcome): void {
  if (outcome.kind !== "applied") return;
  switch (outcome.step.kind) {
    case "moved":
    case "swapped":
      steps.selectPane(workspaceId, outcome.step.pane);
      return;
    case "evenGrid":
    case "leadOthers":
    case "minimized":
    case "resized":
      return;
  }
}
