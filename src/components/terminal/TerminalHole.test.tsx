// @vitest-environment happy-dom
import { act, createElement, createRef } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { AppRuntimeProvider } from "../../app/runtimeContext";
import type { HoleLinks, TerminalSurface } from "../../app/terminalSurface";
import { createFileOpenManager, TerminalSurfaceProvider } from "../../app/testing";
import type { SessionId } from "../../ipc/generated/lifecycle/SessionId";
import { TerminalHole } from "./TerminalHole";

/** A surface that keeps what the holes did with it, in order, and the
 * links each was handed. */
function recordingSurface() {
  const said: string[] = [];
  const holes: HTMLElement[] = [];
  const links: HoleLinks[] = [];
  const surface: TerminalSurface = {
    hole(element: HTMLElement, session: SessionId, handed: HoleLinks) {
      holes.push(element);
      links.push(handed);
      said.push(`hole ${String(session)}`);
      return () => said.push(`let go ${String(session)}`);
    },
  };
  return { surface, said, holes, links };
}

// The app's openers: a URL's browser, and the file-open chain, whose one
// in-app opener passes on every file, so the system's takes it.
const openUrl = vi.fn(async (_url: string) => {});
const systemOpen = vi.fn(async (_path: string) => {});
const declines = { pluginId: "viewer", entry: { id: "preview", label: "Preview", open: async () => false } };
const fileOpen = createFileOpenManager(() => [declines], systemOpen, () => {});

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

  const render = (surface: TerminalSurface, session: SessionId, cwd: string | null = null) =>
    act(() =>
      root.render(
        createElement(
          AppRuntimeProvider,
          { runtime: { fileOpen, shell: { openUrl, listApplications: async () => [] } } },
          createElement(TerminalSurfaceProvider, { surface }, createElement(TerminalHole, { session, input: createRef<HTMLTextAreaElement>(), cwd })),
        ),
      ),
    );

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

  it("opens its terminal's links — a path relative to its cwd — and shows over itself what comes of a click", async () => {
    const { surface, said, links } = recordingSurface();
    render(surface, 7, "/wt");
    const [handed] = links;
    act(() => handed?.open({ kind: "url", target: "https://a.b/c" }, { x: 1, y: 2 }));
    expect(openUrl).toHaveBeenCalledWith("https://a.b/c");
    await act(async () => handed?.open({ kind: "path", target: "src/a.ts" }, { x: 30, y: 40 }));
    expect(systemOpen).toHaveBeenCalledWith("/wt/src/a.ts");
    const hint = () => host.querySelector(".terminal-hole > .pane-hint")?.textContent;
    expect(hint()).toBe("Opened externally");
    act(() => handed?.hint({ x: 5, y: 6 }));
    expect(hint()).toBe("⌘-click to open");
    // A new cwd is read at the next click: the hole stays the one view.
    render(surface, 7, "/other");
    await act(async () => handed?.open({ kind: "path", target: "b.md" }, { x: 0, y: 0 }));
    expect(systemOpen).toHaveBeenLastCalledWith("/other/b.md");
    expect(said).toEqual(["hole 7"]);
  });
});
