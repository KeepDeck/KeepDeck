// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Input } from "../ipc/generated/terminal/Input";
import { createDragManager, DragManagerProvider, type DragManager } from "../ui/dragManager";
import { pointerEvent } from "../ui/dragManager.test-support";
import { present } from "@keepdeck/plugin-api/testing";

// The panes' live sessions, as the registry knows them, and what was sent to
// their terminals: where a drop goes, and what it says there. The drop itself
// is the real one, `deliverPathsToPoint`.
const panes = vi.hoisted(() => ({
  sessions: new Map<string, number>(),
  sent: [] as { session: number; input: Input }[],
}));
vi.mock("./ptyManager", () => ({ livePaneSession: (paneId: string) => panes.sessions.get(paneId) ?? null }));
vi.mock("../ipc/terminal", () => ({
  inputTerminal: (session: number, input: Input) => {
    panes.sent.push({ session, input });
    return Promise.resolve("taken");
  },
}));
vi.mock("../ipc/app", () => ({
  pathsAreImages: (paths: string[]) => Promise.resolve(paths.map(() => false)),
}));

import { usePaneDrag } from "./usePaneDrag";

/** Where the pane sits: `pane-1` takes the box (0, 0)–(100, 100). */
const OVER_PANE = { clientX: 50, clientY: 50 };
const OFF_PANE = { clientX: 300, clientY: 300 };

describe("usePaneDrag — a file row dragged onto a pane, through the app's drag manager", () => {
  let root: Root;
  let drags: DragManager;
  let row: HTMLElement;
  /** What the press lands on: the name inside the row, as in the Files tree. */
  let name: HTMLElement;
  let pane: HTMLElement;
  let field: HTMLTextAreaElement;
  let dropped: string[];
  let clicks: number;
  /** Escapes the agent's terminal — a textarea on the page — heard. */
  let heard: number;

  beforeEach(() => {
    panes.sessions.clear();
    panes.sessions.set("pane-1", 1);
    panes.sent.splice(0);
    dropped = [];
    clicks = 0;
    heard = 0;
    drags = createDragManager();
    // The deck as DeckStage builds it, one pane in the visible layer; the
    // Files plugin's row lives elsewhere on the page.
    document.body.innerHTML = `
      <main class="deck__workspace"><section data-pane-id="pane-1"><textarea></textarea></section></main>
      <div data-kd-drag-path="/repo/notes.md"><span>notes.md</span></div>
      <div id="plain">not a file</div>
      <div id="app"></div>`;
    pane = present(document.querySelector<HTMLElement>("[data-pane-id='pane-1']"), "the pane");
    // happy-dom lays nothing out, so the fixture states the pane's box.
    vi.spyOn(pane, "getBoundingClientRect").mockReturnValue(new DOMRect(0, 0, 100, 100));
    row = present(document.querySelector<HTMLElement>("[data-kd-drag-path]"), "the file row");
    name = present(row.querySelector("span"), "the row's name");
    row.addEventListener("click", () => {
      clicks += 1;
    });
    field = present(pane.querySelector("textarea"), "the terminal's textarea");
    field.addEventListener("keydown", () => {
      heard += 1;
    });
    root = createRoot(present(document.getElementById("app"), "the app root"));
    act(() => root.render(app()));
  });

  afterEach(() => {
    act(() => root.unmount());
    vi.restoreAllMocks();
    document.body.innerHTML = "";
  });

  function Probe() {
    usePaneDrag((paneId) => dropped.push(paneId));
    return null;
  }
  /** The hook mounted as the app mounts it: under the page's drag manager. */
  const app = (mounted = true) =>
    createElement(DragManagerProvider, { manager: drags }, mounted ? createElement(Probe) : null);

  const ghost = () => document.querySelector<HTMLElement>(".pane-drag-ghost");
  /** The row pressed at the pane's middle, then the pointer moved by `dx`. */
  const press = (dx: number, on: Element = name) => {
    on.dispatchEvent(pointerEvent("pointerdown", OVER_PANE));
    pane.dispatchEvent(pointerEvent("pointermove", { clientX: OVER_PANE.clientX + dx, clientY: OVER_PANE.clientY }));
  };
  /** The press released at `at`, and the click the browser makes of it on the row. */
  const release = async (at: { clientX: number; clientY: number } = OVER_PANE) => {
    pane.dispatchEvent(pointerEvent("pointerup", at));
    row.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true }));
    // The delivery answers later: let every promise of it settle.
    await act(() => new Promise((settled) => setTimeout(settled, 0)));
  };
  const escape = () => {
    const event = new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true });
    field.dispatchEvent(event);
    return event;
  };

  it("leaves a press that moves under 5 px a click: no label, no drop", async () => {
    press(4);
    expect(ghost()).toBeNull();
    await release();
    expect(panes.sent).toEqual([]);
    expect(dropped).toEqual([]);
    expect(clicks).toBe(1);
  });

  it("shows the file's label at the pointer from 5 px, and keeps the moves from what is under it", () => {
    let paneHeard = 0;
    pane.addEventListener("pointermove", () => {
      paneHeard += 1;
    });
    press(5);
    expect(ghost()?.textContent).toBe("notes.md");
    expect(ghost()?.style.transform).toBe("translate(67px, 64px)");
    pane.dispatchEvent(pointerEvent("pointermove", { clientX: 60, clientY: 40 }));
    expect(ghost()?.style.transform).toBe("translate(72px, 54px)");
    expect(paneHeard).toBe(0);
  });

  it("writes the path into the pane it is released over, names the pane and eats the release's click", async () => {
    press(10);
    await release();
    expect(panes.sent).toEqual([
      { session: 1, input: { kind: "drop", paths: [{ path: "/repo/notes.md", image: false }] } },
    ]);
    expect(dropped).toEqual(["pane-1"]);
    expect(ghost()).toBeNull();
    expect(clicks).toBe(0);
  });

  it("writes nothing when released off every pane", async () => {
    press(10);
    await release(OFF_PANE);
    expect(panes.sent).toEqual([]);
    expect(dropped).toEqual([]);
    expect(ghost()).toBeNull();
  });

  it("ends the drag on Escape: the label goes, the terminal never hears it, the release drops nothing", async () => {
    press(10);
    const typed = escape();
    expect(ghost()).toBeNull();
    expect(heard).toBe(0);
    expect(typed.defaultPrevented).toBe(true);
    await release();
    expect(panes.sent).toEqual([]);
    expect(dropped).toEqual([]);
  });

  it("keeps the rest of the press from the pane after Escape: its moves and release reach nothing", async () => {
    const paneHeard: string[] = [];
    for (const type of ["pointermove", "pointerup"]) pane.addEventListener(type, () => paneHeard.push(type));
    press(10);
    escape();
    pane.dispatchEvent(pointerEvent("pointermove", { buttons: 1, clientX: 70, clientY: 50 }));
    await release();
    expect(paneHeard).toEqual([]);
    expect(clicks).toBe(0);
  });

  it.each<[string, () => void]>([
    ["the window loses focus", () => window.dispatchEvent(new FocusEvent("blur"))],
    ["the pointer is cancelled", () => pane.dispatchEvent(pointerEvent("pointercancel", OVER_PANE))],
  ])("ends the drag when %s: the label goes, the release drops nothing", async (_how, lose) => {
    press(10);
    lose();
    expect(ghost()).toBeNull();
    await release();
    expect(panes.sent).toEqual([]);
    expect(dropped).toEqual([]);
  });

  it("starts nothing for a press outside a file row", async () => {
    press(10, present(document.getElementById("plain"), "the plain element"));
    expect(ghost()).toBeNull();
    await release();
    expect(panes.sent).toEqual([]);
    expect(dropped).toEqual([]);
  });

  it("ends its drag when it goes: the label goes, Escape and the release are left alone", async () => {
    press(10);
    act(() => root.render(app(false)));
    expect(ghost()).toBeNull();
    const typed = escape();
    expect(heard).toBe(1);
    expect(typed.defaultPrevented).toBe(false);
    await release();
    expect(panes.sent).toEqual([]);
    expect(dropped).toEqual([]);
  });
});
