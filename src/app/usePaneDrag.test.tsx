// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { createDragManager, DragManagerProvider, type DragManager } from "../ui/dragManager";
import { pointerEvent } from "../ui/dragManager.test-support";
import { present } from "@keepdeck/plugin-api/testing";
import { usePaneDrag } from "./usePaneDrag";

/** Where the press starts: over the agent's terminal. */
const AT = { clientX: 50, clientY: 50 };

/**
 * The row's own part of a drag: its threshold, its label, and keeping the
 * gesture's pointer and keys from the agent's terminal under it — a
 * terminal's hole with its text input, here a plain section and textarea.
 * Where a release delivers the path is the delivery's (`dragDrop.ts`), and
 * the path written into a pane's terminal is proved on the app itself
 * (`src/testing/host/pointerDrag.host.test.tsx`).
 */
describe("usePaneDrag — a file row dragged over the page, through the app's drag manager", () => {
  let root: Root;
  let drags: DragManager;
  let row: HTMLElement;
  /** What the press lands on: the name inside the row, as in the Files tree. */
  let name: HTMLElement;
  let terminal: HTMLElement;
  let field: HTMLTextAreaElement;
  let clicks: number;
  /** Escapes the agent's terminal heard. */
  let heard: number;
  /** The pointer events the agent's terminal heard, in order. */
  let pointed: string[];

  beforeEach(() => {
    clicks = 0;
    heard = 0;
    pointed = [];
    drags = createDragManager();
    // An agent's terminal on the page; the Files plugin's row elsewhere.
    document.body.innerHTML = `
      <section id="terminal"><textarea></textarea></section>
      <div data-kd-drag-path="/repo/notes.md"><span>notes.md</span></div>
      <div id="plain">not a file</div>
      <div id="app"></div>`;
    terminal = present(document.getElementById("terminal"), "the agent's terminal");
    for (const type of ["pointermove", "pointerup"]) terminal.addEventListener(type, () => pointed.push(type));
    row = present(document.querySelector<HTMLElement>("[data-kd-drag-path]"), "the file row");
    name = present(row.querySelector("span"), "the row's name");
    row.addEventListener("click", () => {
      clicks += 1;
    });
    field = present(terminal.querySelector("textarea"), "the terminal's textarea");
    field.addEventListener("keydown", () => {
      heard += 1;
    });
    root = createRoot(present(document.getElementById("app"), "the app root"));
    act(() => root.render(app()));
  });

  afterEach(() => {
    act(() => root.unmount());
    document.body.innerHTML = "";
  });

  function Probe() {
    usePaneDrag(() => {});
    return null;
  }
  /** The hook mounted as the app mounts it: under the page's drag manager. */
  const app = (mounted = true) =>
    createElement(DragManagerProvider, { manager: drags }, mounted ? createElement(Probe) : null);

  const ghost = () => document.querySelector<HTMLElement>(".pane-drag-ghost");
  /** The row pressed over the terminal, then the pointer moved by `dx`, the
   * button held. */
  const press = (dx: number, on: Element = name) => {
    on.dispatchEvent(pointerEvent("pointerdown", { ...AT, buttons: 1 }));
    terminal.dispatchEvent(pointerEvent("pointermove", { clientX: AT.clientX + dx, clientY: AT.clientY, buttons: 1 }));
  };
  /** The press released over the terminal, and the click the browser makes
   * of it on the row. */
  const release = async () => {
    terminal.dispatchEvent(pointerEvent("pointerup", AT));
    row.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true }));
    // A release hands the path to the delivery: let it settle.
    await act(() => new Promise((settled) => setTimeout(settled, 0)));
  };
  const escape = () => {
    const event = new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true });
    field.dispatchEvent(event);
    return event;
  };

  it("leaves a press that moves under 5 px a click: no label, its pointer the page's", async () => {
    press(4);
    expect(ghost()).toBeNull();
    await release();
    expect(pointed).toEqual(["pointermove", "pointerup"]);
    expect(clicks).toBe(1);
  });

  it("shows the file's label at the pointer from 5 px, and keeps the moves from what is under it", () => {
    press(5);
    expect(ghost()?.textContent).toBe("notes.md");
    expect(ghost()?.style.transform).toBe("translate(67px, 62px)");
    terminal.dispatchEvent(pointerEvent("pointermove", { clientX: 60, clientY: 40, buttons: 1 }));
    expect(ghost()?.style.transform).toBe("translate(72px, 52px)");
    expect(pointed).toEqual([]);
  });

  it("ends the drag on its release: the label goes, the terminal never hears the release, its click is eaten", async () => {
    press(10);
    await release();
    expect(ghost()).toBeNull();
    expect(pointed).toEqual([]);
    expect(clicks).toBe(0);
  });

  it("ends the drag on Escape: the label goes, the terminal never hears it", () => {
    press(10);
    const typed = escape();
    expect(ghost()).toBeNull();
    expect(heard).toBe(0);
    expect(typed.defaultPrevented).toBe(true);
  });

  it("keeps the rest of the press from the terminal after Escape: its moves and release reach nothing", async () => {
    press(10);
    escape();
    terminal.dispatchEvent(pointerEvent("pointermove", { clientX: 70, clientY: 50, buttons: 1 }));
    await release();
    expect(pointed).toEqual([]);
    expect(clicks).toBe(0);
  });

  it.each<[string, () => void]>([
    ["the window loses focus", () => window.dispatchEvent(new FocusEvent("blur"))],
    ["the pointer is cancelled", () => terminal.dispatchEvent(pointerEvent("pointercancel", AT))],
  ])("ends the drag when %s: the label goes, the release reaches nothing", async (_how, lose) => {
    press(10);
    lose();
    expect(ghost()).toBeNull();
    await release();
    expect(pointed).toEqual([]);
    expect(clicks).toBe(0);
  });

  it("starts nothing for a press outside a file row", async () => {
    press(10, present(document.getElementById("plain"), "the plain element"));
    expect(ghost()).toBeNull();
    await release();
    expect(pointed).toEqual(["pointermove", "pointerup"]);
  });

  it("ends its drag when it goes: the label goes, Escape and the release are left alone", async () => {
    press(10);
    act(() => root.render(app(false)));
    expect(ghost()).toBeNull();
    const typed = escape();
    expect(heard).toBe(1);
    expect(typed.defaultPrevented).toBe(false);
    await release();
    expect(pointed).toEqual(["pointerup"]);
    expect(clicks).toBe(1);
  });

  it("still ends its own drag when it goes after a press the manager refused", () => {
    press(10);
    // A right press on the row while the drag runs: refused, the drag runs on.
    name.dispatchEvent(pointerEvent("pointerdown", { ...AT, button: 2, buttons: 3 }));
    expect(drags.current()).not.toBeNull();
    act(() => root.render(app(false)));
    expect(drags.current()).toBeNull();
    expect(ghost()).toBeNull();
  });
});
