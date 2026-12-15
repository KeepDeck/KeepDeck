import { describe, expect, it } from "vitest";
import type { WindowPhase } from "../../ipc/generated/window/WindowPhase";
import { shellBox } from "./shellBox";

/** The settled window `n`, its view `width` × `height`. */
const settled = (n: number, width: number, height: number): WindowPhase => ({
  settled: true,
  n,
  view: { width, height },
});

describe("shellBox", () => {
  it("stands the shell in the settled window's view while the viewport is that view", () => {
    expect(shellBox(settled(3, 1280, 800), { width: 1280, height: 800 })).toEqual({
      kind: "view",
      width: 1280,
      height: 800,
      n: 3,
    });
  });

  it("stands the shell in a view that ends on half a point, which no whole viewport can match", () => {
    expect(shellBox(settled(2, 1280.5, 799.5), { width: 1280, height: 800 })).toEqual({
      kind: "view",
      width: 1280.5,
      height: 799.5,
      n: 2,
    });
    expect(shellBox(settled(2, 1280.5, 799.5), { width: 1281, height: 799 })).toEqual({
      kind: "view",
      width: 1280.5,
      height: 799.5,
      n: 2,
    });
  });

  it("stands the shell in the view while the viewport lags it by less than a px", () => {
    expect(shellBox(settled(4, 1280, 800), { width: 1280.9, height: 799.1 })).toEqual({
      kind: "view",
      width: 1280,
      height: 800,
      n: 4,
    });
  });

  it("follows the viewport once it is a px or more away from the view, on either axis", () => {
    for (const viewport of [
      { width: 1281, height: 800 },
      { width: 1279, height: 800 },
      { width: 1280, height: 801 },
      { width: 1280, height: 799 },
      { width: 1000, height: 600 },
    ]) {
      expect(shellBox(settled(4, 1280, 800), viewport), JSON.stringify(viewport)).toEqual({ kind: "viewport" });
    }
  });

  it("follows the viewport while the window is not settled", () => {
    const moving: WindowPhase = { settled: false, n: 4, view: { width: 1280, height: 800 } };
    expect(shellBox(moving, { width: 1280, height: 800 })).toEqual({ kind: "viewport" });
  });

  it("follows the viewport while the window has no view, or before its phase is heard", () => {
    const unbuilt: WindowPhase = { settled: true, n: 0, view: null };
    expect(shellBox(unbuilt, { width: 1280, height: 800 })).toEqual({ kind: "viewport" });
    expect(shellBox(null, { width: 1280, height: 800 })).toEqual({ kind: "viewport" });
  });
});
