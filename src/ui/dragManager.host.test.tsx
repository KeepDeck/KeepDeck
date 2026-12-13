// @vitest-environment happy-dom
import { createElement } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { isJsonRecord } from "@keepdeck/plugin-api";
import { startTerminalSurface } from "../app/terminalSurface";
import { NO_CALLS } from "../app/terminalSurface.test-support";
import type { TerminalFact } from "../ipc/generated/terminal/TerminalFact";
import { openSession } from "../ipc/session";
import { startDeck, type Deck } from "../testing/host/deck";
import { callsOf, useHost } from "../testing/host/host";
import { renderInPage } from "../testing/host/page";
import { hex, laid, paneShell } from "../testing/host/terminals";
import { pointerEvent } from "./dragManager.test-support";

/**
 * A pointer drag's Escape, on the app itself: a Pane program says through
 * its title each byte its terminal is sent, its terminal shown through a
 * hole whose text input holds the keyboard, while a file row is dragged
 * through the app's one drag manager — mounted as the app mounts it. The
 * Escape that ends the drag is the drag's own: the terminal's machine never
 * hears it. With no drag under way, Escape reaches the program as before.
 */
describe("a pointer drag's Escape, on the app itself", () => {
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

  it("ends the drag and never reaches the terminal; with no drag under way, it reaches the terminal", async () => {
    const d = (deck = await startDeck(host()));
    await d.workspaceUp();
    const heard: TerminalFact[] = [];
    d.runtime.terminals.subscribe((fact) => heard.push(fact));
    await d.runtime.terminals.claimed();
    const surface = startTerminalSurface(d.runtime.terminals);

    // Ready, then the first byte it reads, then the next.
    const launch = await d.leaseLaunch();
    const session = await openSession(
      paneShell(String.raw`title ready; title "first $(bytes 1)"; title "then $(bytes 1)"; while :; do sleep 0.05; done`),
      launch.permit,
      launch.owner,
      () => {},
    );
    const titles = () => heard.flatMap((fact) => (fact.kind === "title" && fact.session === session.id ? [fact.title] : []));
    const titled = (prefix: string) => titles().some((title) => title.startsWith(prefix));

    // Its hole on the page, the hole's text input inside: where the
    // keyboard is.
    const holed = host().tape.length;
    const element = document.body.appendChild(document.createElement("div"));
    element.style.visibility = "visible";
    element.getBoundingClientRect = () => new DOMRect(0, 0, 800, 480);
    const field = element.appendChild(document.createElement("textarea"));
    surface.hole(element, session.id, NO_CALLS);
    await until("its hole takes its input", () => laid(host(), holed).some(({ terminals }) => terminals.some((shown) => shown.session === session.id && shown.input)));
    await until("its program is ready", () => titles().includes("ready"));

    // A file row dragged through the app's one drag manager: the row's
    // hook mounted under it in the deck's page, as the app mounts it.
    const { createDragManager, DragManagerProvider } = await import("./dragManager");
    const { usePaneDrag } = await import("../app/usePaneDrag");
    const drags = createDragManager();
    function Rows() {
      usePaneDrag(() => {});
      return null;
    }
    unmount = await renderInPage(d, function Page() {
      return createElement(DragManagerProvider, { manager: drags }, createElement(Rows));
    });
    const row = document.body.appendChild(document.createElement("div"));
    row.setAttribute("data-kd-drag-path", "/tmp/notes.md");
    row.dispatchEvent(pointerEvent("pointerdown"));
    row.dispatchEvent(pointerEvent("pointermove", { clientX: 10 }));
    expect(document.querySelector(".pane-drag-ghost")).not.toBeNull();

    // Escape in the hole's input ends the drag, and is the drag's own.
    const mark = host().tape.length;
    expect(press(field, "Escape", 27).defaultPrevented).toBe(true);
    expect(document.querySelector(".pane-drag-ghost")).toBeNull();

    // The first byte the program reads is the Enter pressed next: the
    // Escape never reached its terminal.
    press(field, "Enter", 13);
    await until("it read a first byte", () => titled("first "));
    expect(titles()).toEqual(["ready", `first ${hex("\r")}`]);
    expect(keysSent(mark)).toEqual(["Enter"]);

    // With no drag under way, Escape reaches it as before.
    press(field, "Escape", 27);
    await until("it read a next byte", () => titled("then "));
    expect(titles()).toEqual(["ready", `first ${hex("\r")}`, `then ${hex("\x1b")}`]);
    expect(keysSent(mark)).toEqual(["Enter", "Escape"]);
  });
});
