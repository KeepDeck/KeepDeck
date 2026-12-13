/**
 * The form a pane's terminal is counted by.
 *
 * A tile's terminal is counted by its hole's form at the stage's area, the
 * form its first size was counted by. The exit strip, while it stands under
 * the terminal once its program ended, takes a row of the pane's body the
 * form does not know: counted by the form, the terminal's last lines would
 * go under the strip, which covers none of the last output. So while the
 * strip stands the hole is counted by its box, and an ended terminal has no
 * program to keep its size for.
 */
import type { HoleForm } from "../../ipc/generated/terminal/HoleForm";
import type { PaneExitView } from "../paneExitView";

/** The form the hole of a pane whose tile is of `form` is counted by, the
 * pane's exit strip `exit`: none while the strip stands. */
export function holeForm(form: HoleForm | null, exit: PaneExitView | null): HoleForm | null {
  return exit === null ? form : null;
}
