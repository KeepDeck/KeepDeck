import { vi } from "vitest";

/** happy-dom does not lay out inline text. Supply the browser's glyph boxes
 * while retaining real ranges across the text, mark and token nodes. */
export function glyphRects(measure: (line: number, column: number) => DOMRect) {
  return vi.spyOn(Range.prototype, "getBoundingClientRect").mockImplementation(function (this: Range) {
    const cell = this.startContainer.parentElement?.closest<HTMLElement>("[data-line]");
    if (!cell) throw new Error("Missing code cell");
    const prefix = document.createRange();
    prefix.selectNodeContents(cell);
    prefix.setEnd(this.startContainer, this.startOffset);
    return measure(Number(cell.dataset.line), prefix.toString().length);
  });
}
