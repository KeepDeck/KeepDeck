// @vitest-environment happy-dom
import { act, createElement, createRef } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import type { BoxRect } from "../../ipc/generated/arrangement/BoxRect";
import type { DropPreviewView } from "../../presentation/stage/dropZones";
import { DropPreview, MoveChip } from "./DropPreview";

const box = (left: number, top: number, right: number, bottom: number): BoxRect => ({ left, top, right, bottom });

/** The plan's figure 8: analyst moved to the right of impl-2 at the foot
 * of the lead's stack — four tiles laid anew, analyst among them. Its words
 * are the view's own, nothing the layer could say of itself. */
const MOVES: DropPreviewView = {
  dim: box(830.4, 652.5, 1376, 864),
  outlines: [
    { key: "impl-1", rect: box(830.4, 0, 1376, 284), text: "impl-1 at 67 by 15", source: false },
    { key: "impl-2", rect: box(830.4, 290, 1100.2, 574), text: "impl-2 at 33 by 15", source: false },
    { key: "analyst", rect: box(1106.2, 290, 1376, 574), text: "analyst at 33 by 15", source: true },
    { key: "reviewer", rect: box(830.4, 580, 1376, 864), text: "reviewer at 67 by 15", source: false },
  ],
  noRoom: null,
};

/** reviewer aimed beside impl-2 once impl-2 is a half already: no room. */
const NO_ROOM: DropPreviewView = {
  dim: box(830.4, 580, 1376, 864),
  outlines: [],
  noRoom: { rect: box(830.4, 290, 1100.2, 574), text: "nowhere to stand" },
};

/** Where an element stands in the layer, as its style sets it, px: left,
 * top, width, height. */
function edges(element: HTMLElement): number[] {
  const { left, top, width, height } = element.style;
  return [left, top, width, height].map((value) => {
    expect(value).toMatch(/px$/);
    return parseFloat(value);
  });
}

/** `rect` as the layer should draw it: left, top, width, height. */
const drawn = (rect: BoxRect) => [rect.left, rect.top, rect.right - rect.left, rect.bottom - rect.top];

function expectAt(element: HTMLElement, rect: BoxRect): void {
  const got = edges(element);
  drawn(rect).forEach((want, at) => {
    expect(got[at]).toBeCloseTo(want, 6);
  });
}

describe("DropPreview", () => {
  let root: Root;

  const render = (view: DropPreviewView) => act(() => root.render(createElement(DropPreview, { view })));

  beforeEach(() => {
    document.body.innerHTML = "<div id='host'></div>";
    root = createRoot(present(document.getElementById("host"), "the host element"));
  });

  afterEach(() => {
    act(() => root.unmount());
  });

  const layer = () => present(document.querySelector<HTMLElement>(".deck__drop"), "the layer");
  const dims = () => [...layer().querySelectorAll<HTMLElement>(":scope > .deck__drop-dim")];
  const outlines = () => [...layer().querySelectorAll<HTMLElement>(":scope > .deck__drop-tile--lands")];
  const noRooms = () => [...layer().querySelectorAll<HTMLElement>(":scope > .deck__drop-tile--noroom")];
  const label = (element: HTMLElement) => present(element.querySelector<HTMLElement>(":scope > .deck__drop-label"), "a label");

  it("dims the tile moved where the view stands it", () => {
    render(MOVES);
    expect(dims()).toHaveLength(1);
    expectAt(dims()[0], MOVES.dim);
    expect(dims()[0].textContent).toBe("");
  });

  it("outlines each tile a release lays anew where it lands, named as the view names it", () => {
    render(MOVES);
    expect(outlines()).toHaveLength(MOVES.outlines.length);
    outlines().forEach((outline, at) => {
      expectAt(outline, MOVES.outlines[at].rect);
      expect(label(outline).textContent).toBe(MOVES.outlines[at].text);
    });
    expect(noRooms()).toEqual([]);
  });

  it("rims the pill of the tile moved, and of no other", () => {
    render(MOVES);
    expect(outlines().map((outline) => label(outline).className)).toEqual([
      "deck__drop-label",
      "deck__drop-label",
      "deck__drop-label deck__drop-label--source",
      "deck__drop-label",
    ]);
  });

  it("marks the target a release has no room on, with what the view says, and outlines nothing", () => {
    render(NO_ROOM);
    expect(outlines()).toEqual([]);
    expect(noRooms()).toHaveLength(1);
    expectAt(noRooms()[0], present(NO_ROOM.noRoom, "the view's no room").rect);
    expect(label(noRooms()[0]).className).toBe("deck__drop-label deck__drop-label--noroom");
    expect(label(noRooms()[0]).textContent).toBe("nowhere to stand");
    expectAt(dims()[0], NO_ROOM.dim);
  });

  it("draws the dimmed tile alone while a release would move nothing", () => {
    render({ dim: MOVES.dim, outlines: [], noRoom: null });
    expect(layer().children).toHaveLength(1);
    expect(dims()).toHaveLength(1);
  });

  it("says no word of its own: every word on it is the view's", () => {
    render(MOVES);
    expect(layer().textContent).toBe(MOVES.outlines.map((outline) => outline.text).join(""));
    render(NO_ROOM);
    expect(layer().textContent).toBe("nowhere to stand");
  });

  it("is a picture to a screen reader: hidden from it", () => {
    render(MOVES);
    expect(layer().getAttribute("aria-hidden")).toBe("true");
  });
});

describe("MoveChip", () => {
  let root: Root;
  const chipRef = createRef<HTMLDivElement>();

  const render = (name: string) => act(() => root.render(createElement(MoveChip, { name, chipRef })));

  beforeEach(() => {
    document.body.innerHTML = "<div id='host'></div>";
    root = createRoot(present(document.getElementById("host"), "the host element"));
  });

  afterEach(() => {
    act(() => root.unmount());
  });

  const chip = () => present(document.querySelector<HTMLElement>(".deck__move-chip"), "the chip");

  it("names the tile moved as it is given, with no word of its own", () => {
    for (const name of ["impl-2", "reviewer"]) {
      render(name);
      expect(chip().textContent).toBe(name);
    }
  });

  it("hands the wiring the chip, for it to stand beside the pointer", () => {
    render("impl-2");
    expect(chipRef.current).toBe(chip());
  });

  it("stands where the wiring puts it, a render leaving it there", () => {
    render("impl-2");
    expect(chip().getAttribute("style")).toBeNull();
    present(chipRef.current, "the chip handed over").style.transform = "translate(512px, 300px)";
    render("analyst");
    expect(chip().textContent).toBe("analyst");
    expect(chip().style.transform).toBe("translate(512px, 300px)");
  });

  it("is a picture to a screen reader: hidden from it", () => {
    render("impl-2");
    expect(chip().getAttribute("aria-hidden")).toBe("true");
  });
});
