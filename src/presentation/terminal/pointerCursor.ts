import type { CursorKind } from "../../ipc/generated/terminal/CursorKind";

/** The CSS cursor of each kind a view says the pointer shows over it. */
const CURSORS: Record<CursorKind, string> = {
  text: "text",
  pointer: "pointer",
  default: "default",
  crosshair: "crosshair",
};

/** The CSS cursor a hole shows for `kind`, as its view says: the text's I
 * over text, a hand over a link, the arrow while the program hears the mouse
 * or over the scrollbar, a crosshair while Option drags a rectangle. */
export function pointerCursor(kind: CursorKind): string {
  return CURSORS[kind];
}
