import { describe, expect, it } from "vitest";
import { styledDocument } from "./testSupport";

// No DOM environment here, on purpose: the document is the helper's own, as
// the host harness — which runs in node — has it.
describe("styledDocument", () => {
  it("cascades the app's own styles: the stage's grid has the padding deck.css gives it", () => {
    const doc = styledDocument();
    const grid = doc.createElement("div");
    grid.className = "deck__grid";
    doc.body.append(grid);
    const style = doc.defaultView?.getComputedStyle(grid);

    expect(style?.padding).toBe("0px 6px 6px");
  });
});
