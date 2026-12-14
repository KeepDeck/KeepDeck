// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import type { Frame } from "../../ipc/generated/arrangement/Frame";
import type { Tile } from "../../ipc/generated/arrangement/Tile";
import { tileStyle } from "../../presentation/stage/stageCss";
import { GestureLabels } from "./GestureLabels";
import { gestureSides } from "./GestureLabels.test-support";

/** Three tiles in a row, each a third of the box. */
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
};

describe("GestureLabels", () => {
  let root: Root;
  let labels: [string, HTMLElement | null][];

  const render = (frame: Frame) =>
    act(() =>
      root.render(
        createElement(GestureLabels, {
          frame,
          labelRef: (pane, element) => {
            labels.push([pane, element]);
          },
        }),
      ),
    );

  beforeEach(() => {
    document.body.innerHTML = "<div id='host'></div>";
    root = createRoot(present(document.getElementById("host"), "the host element"));
    labels = [];
    render(FRAME);
  });

  afterEach(() => {
    act(() => root.unmount());
  });

  const layer = () => present(document.querySelector<HTMLElement>(".deck__gesture"), "the layer");
  const boxes = () => [...layer().querySelectorAll<HTMLElement>(":scope > .deck__gesture-tile")];

  it("lays a box on each tile of the press's picture, a label in each", () => {
    expect(boxes()).toHaveLength(3);
    for (const box of boxes()) expect(box.querySelectorAll(":scope > .deck__gesture-label")).toHaveLength(1);
  });

  it("stands each box where the stage stands its tile, on the grid's lines (tileStyle)", () => {
    expect(gestureSides(FRAME)).toEqual(FRAME.tiles.map((tile) => [tile.pane, tileStyle(tile)]));
  });

  it("hands each tile's label to its writer, by its pane, and takes it back as the layer goes", () => {
    const drawn = boxes().map((box) => box.querySelector(".deck__gesture-label"));
    expect(labels).toEqual([
      ["pane-1", drawn[0]],
      ["pane-2", drawn[1]],
      ["pane-3", drawn[2]],
    ]);
    labels = [];
    act(() => root.unmount());
    expect(labels).toEqual([
      ["pane-1", null],
      ["pane-2", null],
      ["pane-3", null],
    ]);
    // The afterEach unmount finds nothing left to do.
    root = createRoot(present(document.getElementById("host"), "the host element"));
  });

  it("leaves what a label says and its dimming to its writer, a render over them included", () => {
    const [label] = boxes().map((box) => present(box.querySelector<HTMLElement>(".deck__gesture-label"), "a label"));
    expect(label.textContent).toBe("");
    label.textContent = "130×52\n40 columns · push to go narrower";
    label.setAttribute("data-dim", "");
    render({ ...FRAME });
    const [again] = boxes().map((box) => present(box.querySelector<HTMLElement>(".deck__gesture-label"), "a label"));
    expect(again).toBe(label);
    expect(again.textContent).toBe("130×52\n40 columns · push to go narrower");
    expect(again.hasAttribute("data-dim")).toBe(true);
  });

  it("sets no line of its own: its boxes stand on the grid's, the gesture's line too", () => {
    expect(layer().style.length).toBe(0);
  });

  it("is a picture to a screen reader: hidden from it", () => {
    expect(layer().getAttribute("aria-hidden")).toBe("true");
  });
});
