// @vitest-environment happy-dom
import { writeFileSync } from "node:fs";
import { join } from "node:path";
import { createElement } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { isJsonRecord } from "@keepdeck/plugin-api";
import { startTerminalSurface } from "../../app/terminalSurface";
import { NO_CALLS } from "../../app/terminalSurface.test-support";
import type { TerminalFact } from "../../ipc/generated/terminal/TerminalFact";
import { pointerEvent } from "../../ui/dragManager.test-support";
import { startDeck, type Deck } from "./deck";
import { callsOf, useHost } from "./host";
import { renderInPage } from "./page";
import { hex, laid, paneShell } from "./terminals";

/** The pane the drags are released over. */
const PANE = "pane-drop";
/** A point inside the pane's tile, and one off every pane. */
const OVER = { clientX: 50, clientY: 50 };
const OFF = { clientX: 900, clientY: 600 };

/**
 * A pointer drag of a file row, on the app itself: a Pane program, run in
 * the app's own session registry as a pane's, says through its title each
 * byte its terminal is sent. Its terminal is shown through a hole in the
 * pane's tile on the deck's stage, the hole's text input holding the
 * keyboard, and the program asks for the mouse in SGR — so a pointer event
 * that reached the hole would reach it as bytes too. The row is dragged
 * through the app's one drag manager, its hook mounted as the app mounts it.
 */
describe("a file row's pointer drag, on the app itself", () => {
  const host = useHost();
  let deck: Deck | null = null;
  let unmount: (() => void) | null = null;

  afterEach(() => {
    unmount?.();
    unmount = null;
    deck?.dispose();
    deck = null;
  });

  const until = (label: string, ok: () => boolean) => host().until(label, ok, 15_000);

  /** `key` pressed with the keyboard in `target`: the keydown, as the page
   * is given it. */
  const press = (target: EventTarget, key: string, keyCode: number): KeyboardEvent => {
    const event = new KeyboardEvent("keydown", { key, code: key, keyCode, bubbles: true, cancelable: true });
    target.dispatchEvent(event);
    return event;
  };

  /** The keys the page sent the terminals from `mark` on the tape, in order. */
  const keysSent = (mark: number): string[] =>
    callsOf(host(), "term_input", mark).flatMap((args) => {
      const input = isJsonRecord(args) ? args.input : null;
      const pressed = isJsonRecord(input) && input.kind === "key" ? input.press : null;
      return isJsonRecord(pressed) && typeof pressed.key === "string" ? [pressed.key] : [];
    });

  /** `script` run as `PANE`'s program once it asked for the mouse, its
   * terminal in a hole in the pane's tile, and a file row's hook under the
   * app's drag manager: the program's titles, the hole's text input, the
   * tile, and the panes the row's drops named. */
  async function paneUnderRows(script: string) {
    const d = (deck = await startDeck(host()));
    await d.workspaceUp();
    const heard: TerminalFact[] = [];
    d.runtime.terminals.subscribe((fact) => heard.push(fact));
    await d.runtime.terminals.claimed();
    const surface = startTerminalSurface(d.runtime.terminals, { phase: d.runtime.windowPhase, measure: d.runtime.stageMeasure, gesture: d.runtime.stageGesture }, d.runtime.hints);
    // The deck's own modules: loaded after it started.
    const { acquirePane, livePaneSession } = await import("../../app/ptyManager");
    const { createDragManager, DragManagerProvider } = await import("../../ui/dragManager");
    const { usePaneDrag } = await import("../../app/usePaneDrag");

    acquirePane(PANE, paneShell(String.raw`printf '\033[?1000h\033[?1002h\033[?1006h'; ${script}`), await d.leaseLaunch());
    await until("its program runs", () => livePaneSession(PANE) !== null);
    const session = livePaneSession(PANE);
    if (session === null) throw new Error("its program is gone");
    const titles = () => heard.flatMap((fact) => (fact.kind === "title" && fact.session === session ? [fact.title] : []));

    // The pane's tile on the visible stage, the top-left of the window;
    // its terminal's hole inside it, the hole's text input inside that.
    const stage = document.body.appendChild(document.createElement("main"));
    stage.className = "deck__workspace";
    const tile = stage.appendChild(document.createElement("section"));
    tile.dataset.paneId = PANE;
    tile.style.visibility = "visible";
    tile.getBoundingClientRect = () => new DOMRect(0, 0, 800, 480);
    const field = tile.appendChild(document.createElement("textarea"));
    const holed = host().tape.length;
    surface.hole(tile, session, NO_CALLS);
    await until("its hole takes its input", () => laid(host(), holed).some(({ terminals }) => terminals.some((shown) => shown.session === session && shown.input)));
    await until("its program is ready", () => titles().includes("ready"));

    const drags = createDragManager();
    const named: string[] = [];
    function Rows() {
      usePaneDrag((paneId) => named.push(paneId));
      return null;
    }
    unmount = await renderInPage(d, function Page() {
      return createElement(DragManagerProvider, { manager: drags }, createElement(Rows));
    });
    return { titles, field, tile, named };
  }

  /** A row of the Files tree for `path`, pressed off the panes and dragged
   * over the tile to `at`, the button held. */
  const drag = (path: string, tile: HTMLElement, at: { clientX: number; clientY: number }) => {
    const row = document.body.appendChild(document.createElement("div"));
    row.setAttribute("data-kd-drag-path", path);
    row.dispatchEvent(pointerEvent("pointerdown", { ...OFF, buttons: 1 }));
    tile.dispatchEvent(pointerEvent("pointermove", { ...at, buttons: 1 }));
    expect(document.querySelector(".pane-drag-ghost")).not.toBeNull();
  };

  it("ends the drag on Escape: neither the Escape nor the rest of the press reaches the terminal; with no drag under way, Escape does", async () => {
    // Ready, then the first byte it reads, then the next.
    const pane = await paneUnderRows(String.raw`title ready; title "first $(bytes 1)"; title "then $(bytes 1)"; while :; do sleep 0.05; done`);
    drag("/tmp/notes.md", pane.tile, OVER);

    // Escape in the hole's input ends the drag, and is the drag's own.
    const mark = host().tape.length;
    expect(press(pane.field, "Escape", 27).defaultPrevented).toBe(true);
    expect(document.querySelector(".pane-drag-ghost")).toBeNull();
    // The press goes on over the tile, still held, and is let go there.
    pane.tile.dispatchEvent(pointerEvent("pointermove", { clientX: 60, clientY: 40, buttons: 1 }));
    pane.tile.dispatchEvent(pointerEvent("pointerup", { clientX: 60, clientY: 40 }));

    // The first byte the program reads is the Enter pressed next: neither
    // the Escape, nor the mouse, nor a dropped path reached its terminal.
    press(pane.field, "Enter", 13);
    await until("it read a first byte", () => pane.titles().some((title) => title.startsWith("first ")));
    expect(pane.titles()).toEqual(["ready", `first ${hex("\r")}`]);
    expect(keysSent(mark)).toEqual(["Enter"]);
    expect(pane.named).toEqual([]);

    // With no drag under way, Escape reaches it as before.
    press(pane.field, "Escape", 27);
    await until("it read a next byte", () => pane.titles().some((title) => title.startsWith("then ")));
    expect(pane.titles()).toEqual(["ready", `first ${hex("\r")}`, `then ${hex("\x1b")}`]);
    expect(keysSent(mark)).toEqual(["Enter", "Escape"]);
  });

  it("writes the path into the terminal of the pane it is released over, and nothing off every pane", async () => {
    const file = join(host().work, "notes.md");
    writeFileSync(file, "notes\n");
    // Ready, then as many bytes as the path has.
    const pane = await paneUnderRows(String.raw`title ready; title "dropped $(bytes ${new TextEncoder().encode(file).length})"; while :; do sleep 0.05; done`);

    // Released off every pane: nothing is written, nothing named.
    drag(file, pane.tile, OVER);
    window.dispatchEvent(pointerEvent("pointerup", OFF));
    expect(document.querySelector(".pane-drag-ghost")).toBeNull();

    // Released over the pane: its terminal is written the path — the first
    // bytes its program reads, no mouse report before them — and the pane
    // is named.
    drag(file, pane.tile, OVER);
    pane.tile.dispatchEvent(pointerEvent("pointerup", OVER));
    await until("it read the path", () => pane.titles().some((title) => title.startsWith("dropped ")));
    expect(pane.titles()).toEqual(["ready", `dropped ${hex(file)}`]);
    await until("the drop named its pane", () => pane.named.length > 0);
    expect(pane.named).toEqual([PANE]);
  });
});
