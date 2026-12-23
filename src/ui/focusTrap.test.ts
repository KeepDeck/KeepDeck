// @vitest-environment happy-dom
import { describe, expect, it } from "vitest";
// @vitest-environment happy-dom
import { stopsBefore, tabStops, trappedTab } from "./focusTrap";

describe("trappedTab — Tab inside a modal layer", () => {
  it("wraps at the ends, and lets the browser step in between", () => {
    expect(trappedTab(3, 2, false)).toBe(0);
    expect(trappedTab(3, 0, true)).toBe(2);
    expect(trappedTab(3, 1, false)).toBeNull();
    expect(trappedTab(3, 1, true)).toBeNull();
  });

  it("keeps a single stop — a palette's field — where it is", () => {
    expect(trappedTab(1, 0, false)).toBe(0);
    expect(trappedTab(1, 0, true)).toBe(0);
  });

  it("brings the keyboard in from outside, and holds it where there is no stop", () => {
    expect(trappedTab(3, -1, false)).toBe(0);
    expect(trappedTab(3, -1, true)).toBe(2);
    expect(trappedTab(0, -1, false)).toBe(-1);
  });

  it("goes on from a box a script focused, by the stops before it", () => {
    expect(trappedTab(3, -1, false, 1)).toBe(1);
    expect(trappedTab(3, -1, true, 1)).toBe(0);
    expect(trappedTab(3, -1, false, 3)).toBe(0);
    const layer = document.body.appendChild(document.createElement("div"));
    layer.innerHTML = '<button></button><div tabindex="-1"><button></button></div>';
    expect(stopsBefore(tabStops(layer), layer.querySelector("div"))).toBe(1);
    layer.remove();
  });
});

describe("tabStops — what Tab reaches in a layer", () => {
  it("is every focusable in order, but what opted out of the Tab order or is disabled", () => {
    const layer = document.createElement("div");
    layer.innerHTML = [
      `<input id="a">`,
      `<button id="b" tabindex="-1"></button>`,
      `<button id="c" disabled></button>`,
      `<button id="c2" disabled tabindex="0"></button>`,
      `<a id="d" href="#"></a>`,
      `<div id="e" tabindex="0"></div>`,
      `<svg><rect id="e2" tabindex="0"></rect><rect tabindex="-1"></rect></svg>`,
      `<input id="f" type="hidden">`,
      `<button id="g" hidden></button>`,
      `<div hidden><button id="h"></button></div>`,
      `<div style="display: none"><button id="i"></button></div>`,
      `<button id="j" style="visibility: hidden"></button>`,
      `<div inert><button id="k"></button></div>`,
      `<fieldset disabled><button id="l"></button></fieldset>`,
    ].join("");
    document.body.append(layer);
    expect(tabStops(layer).map((el) => el.id)).toEqual(["a", "d", "e", "e2"]);
    layer.remove();
  });
});
