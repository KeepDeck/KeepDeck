// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import type { Frame } from "../../ipc/generated/arrangement/Frame";
import type { Tile } from "../../ipc/generated/arrangement/Tile";
import { StagePreview } from "./StagePreview";

/** Three tiles in a row, each a third of the box, the shown one last. */
const tiles: Tile[] = ["pane-1", "pane-2", "pane-3"].map((pane, at) => ({
  pane,
  left: { line: at === 0 ? 0 : at + 1, px: 6 },
  right: { line: at === 2 ? 1 : at + 2, px: -6 },
  top: { line: 0, px: 0 },
  bottom: { line: 1, px: -6 },
  hole: { widthOf: 1 / 3, widthPx: -14, heightOf: 1, heightPx: -36 },
}));
const FRAME: Frame = {
  across: [
    { of: 0, px: 0 },
    { of: 1, px: 0 },
    { of: 1 / 3, px: 0 },
    { of: 2 / 3, px: 0 },
  ],
  down: [
    { of: 0, px: 0 },
    { of: 1, px: 0 },
  ],
  tiles,
  dividers: [],
  corners: [],
  tray: false,
  changed: ["pane-2", "pane-3"],
};
const names: Record<string, string> = { "pane-1": "lead", "pane-2": "impl-1", "pane-3": "impl-2" };

describe("StagePreview", () => {
  let root: Root;

  beforeEach(() => {
    document.body.innerHTML = "<div id='host'></div>";
    root = createRoot(present(document.getElementById("host"), "the host element"));
    act(() => root.render(createElement(StagePreview, { frame: FRAME, pane: "pane-3", nameOf: (paneId) => names[paneId] })));
  });

  afterEach(() => {
    act(() => root.unmount());
  });

  const layer = () => present(document.querySelector<HTMLElement>(".deck__preview"), "the preview");

  it("draws each tile of the frame named, marked as the view says: the one shown, the changed, the same", () => {
    const drawn = [...layer().querySelectorAll<HTMLElement>(".deck__preview-tile")];
    expect(drawn.map((tile) => tile.className)).toEqual([
      "deck__preview-tile deck__preview-tile--same",
      "deck__preview-tile deck__preview-tile--changed",
      "deck__preview-tile deck__preview-tile--shown",
    ]);
    expect(drawn.map((tile) => tile.querySelector(".deck__preview-name")?.textContent)).toEqual(["lead", "impl-1", "impl-2"]);
  });

  it("holds the frame's own lines on its box, for its tiles to stand on", () => {
    // A tile's sides are calc() over these (tileStyle, held by its own
    // tests); the test DOM drops a side it cannot resolve, the lines it keeps.
    const lines = layer().style;
    expect(Array.from({ length: lines.length }, (_, at) => lines.item(at)).sort()).toEqual([
      "--kd-x0",
      "--kd-x1",
      "--kd-x2",
      "--kd-x3",
      "--kd-y0",
      "--kd-y1",
    ]);
    expect(lines.getPropertyValue("--kd-x2")).toBe("calc(0.3333333333333333 * 100% + 0px)");
  });

  it("is a picture to a screen reader: hidden from it", () => {
    expect(layer().getAttribute("aria-hidden")).toBe("true");
  });
});
