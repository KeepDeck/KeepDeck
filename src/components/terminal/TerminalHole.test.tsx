// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import type { TerminalSurface } from "../../app/terminalSurface";
import { TerminalSurfaceProvider } from "../../app/testing";
import type { SessionId } from "../../ipc/generated/lifecycle/SessionId";
import { NO_FACTS } from "../../presentation/terminal/surfaceFacts";
import { TerminalHole } from "./TerminalHole";

/** A surface that keeps what the holes did with it, in order. */
function recordingSurface() {
  const said: string[] = [];
  const holes: HTMLElement[] = [];
  const surface: TerminalSurface = {
    hole(element: HTMLElement, session: SessionId) {
      holes.push(element);
      said.push(`hole ${String(session)}`);
      return () => said.push(`let go ${String(session)}`);
    },
    facts: { subscribe: () => () => {}, snapshot: () => NO_FACTS },
  };
  return { surface, said, holes };
}

/** The hole as drawn, over a surface that records — what is measured and
 * shown through it is the surface's to decide; this pins only what the hole
 * draws and that it hands its element to the surface while it is mounted. */
describe("TerminalHole", () => {
  let host: HTMLElement;
  let root: Root;

  beforeEach(() => {
    host = document.createElement("div");
    document.body.appendChild(host);
    root = createRoot(host);
  });

  afterEach(() => {
    act(() => root.unmount());
    document.body.innerHTML = "";
  });

  const render = (surface: TerminalSurface, session: SessionId) =>
    act(() => root.render(createElement(TerminalSurfaceProvider, { surface }, createElement(TerminalHole, { session }))));

  it("draws an empty hole with its input inside, never seen and out of the tab order", () => {
    render(recordingSurface().surface, 7);
    const hole = host.querySelector(".terminal-hole");
    expect(hole?.children.length).toBe(1);
    const input = hole?.querySelector("textarea");
    expect(input?.className).toBe("terminal-hole__input");
    expect(input?.getAttribute("aria-hidden")).toBe("true");
    expect(input?.tabIndex).toBe(-1);
    expect(input?.getAttribute("autocapitalize")).toBe("off");
    expect(input?.getAttribute("autocomplete")).toBe("off");
    expect(input?.getAttribute("autocorrect")).toBe("off");
    expect(input?.getAttribute("spellcheck")).toBe("false");
  });

  it("is the surface's hole for its terminal while mounted, and let go when it shows another or unmounts", () => {
    const { surface, said, holes } = recordingSurface();
    render(surface, 7);
    expect(said).toEqual(["hole 7"]);
    expect(holes).toEqual([host.querySelector(".terminal-hole")]);
    render(surface, 8);
    expect(said).toEqual(["hole 7", "let go 7", "hole 8"]);
    act(() => root.unmount());
    expect(said).toEqual(["hole 7", "let go 7", "hole 8", "let go 8"]);
    root = createRoot(host);
  });
});
