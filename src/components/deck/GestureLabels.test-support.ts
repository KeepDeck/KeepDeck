import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import type { Frame } from "../../ipc/generated/arrangement/Frame";
import { GestureLabels } from "./GestureLabels";

/**
 * The sides each box of the gesture's layer over `frame` stands on, by its
 * pane, as React writes them — read off the layer's markup, since the test
 * DOM drops a side it cannot resolve, as a `calc()` over the grid's lines.
 */
export function gestureSides(frame: Frame): [string, Record<string, string>][] {
  const layer = document.createElement("div");
  layer.innerHTML = renderToStaticMarkup(createElement(GestureLabels, { frame, lines: [], labelRef: () => {} }));
  const boxes = [...layer.querySelectorAll<HTMLElement>(".deck__gesture-tile")];
  return boxes.map((box, at): [string, Record<string, string>] => [
    frame.tiles[at].pane,
    Object.fromEntries(
      (box.getAttribute("style") ?? "")
        .split(";")
        .map((side) => side.split(/:(.*)/s).slice(0, 2))
        .filter((side): side is [string, string] => side.length === 2),
    ),
  ]);
}
