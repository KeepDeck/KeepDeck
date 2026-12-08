// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { SessionId } from "../ipc/generated/lifecycle/SessionId";
import type { Input } from "../ipc/generated/terminal/Input";
import type { TerminalFact } from "../ipc/generated/terminal/TerminalFact";
import { heard, NO_FACTS } from "../presentation/terminal/surfaceFacts";

// The terminal core's doors: what the surface sends each terminal, in order.
const core = vi.hoisted(() => ({ sent: [] as { session: number; input: Input }[] }));
vi.mock("../ipc/terminal", () => ({
  inputTerminal: (session: number, input: Input) => {
    core.sent.push({ session, input });
    return Promise.resolve("taken");
  },
  layoutTerminals: () => Promise.resolve(),
}));

import { startTerminalSurface } from "./terminalSurface";
import type { TerminalWindow } from "./terminalWindow";

/** A page life's terminals as the surface reads them, their facts told by
 * the case — the claim's answer never in, so the surface lays nothing out. */
function windowTold() {
  let facts = NO_FACTS;
  const listeners = new Set<(fact: TerminalFact) => void>();
  const terminals: TerminalWindow = {
    claim: () => new Promise(() => {}),
    claimed: () => new Promise(() => {}),
    facts: () => facts,
    subscribe(listener) {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    dispose() {},
  };
  return {
    terminals,
    tell(fact: TerminalFact) {
      facts = heard(facts, fact);
      for (const listener of [...listeners]) listener(fact);
    },
  };
}

/** A hole as TerminalHole renders it: its box, its text input in it. */
function holeElement(): { element: HTMLElement; input: HTMLTextAreaElement } {
  const element = document.body.appendChild(document.createElement("div"));
  const input = element.appendChild(document.createElement("textarea"));
  return { element, input };
}

const SESSION: SessionId = 7;
const sent = () => core.sent.filter(({ session }) => session === SESSION).map(({ input }) => input);

/** A composition event carrying `data`, as WebKit gives it: happy-dom's
 * CompositionEvent takes no `data`. */
function composition(type: string, data: string): Event {
  return Object.defineProperty(new Event(type), "data", { value: data });
}

/** Type `data` into the input as a browser does: its value, then `input`. */
function typeInto(input: HTMLTextAreaElement, data: string): void {
  input.value += data;
  input.dispatchEvent(new Event("input"));
}

describe("the terminal surface's holes, their text input", () => {
  let told: ReturnType<typeof windowTold>;
  let hole: { element: HTMLElement; input: HTMLTextAreaElement };
  let letGo: () => void;

  beforeEach(() => {
    vi.useFakeTimers();
    core.sent.splice(0);
    document.body.innerHTML = "";
    told = windowTold();
    hole = holeElement();
    letGo = startTerminalSurface(told.terminals).hole(hole.element, SESSION);
  });

  afterEach(() => {
    letGo();
    vi.useRealTimers();
  });

  it("sends a composition as it changes, then none and its text once it has ended, the input left empty", () => {
    hole.input.dispatchEvent(composition("compositionstart", ""));
    hole.input.dispatchEvent(composition("compositionupdate", "ni"));
    typeInto(hole.input, "ni");
    hole.input.dispatchEvent(composition("compositionupdate", "你"));
    hole.input.value = "你";
    hole.input.dispatchEvent(composition("compositionend", "你"));
    // Its end is read once the browser has put its text in.
    expect(sent()).toEqual([
      { kind: "compose", view: 1, text: "" },
      { kind: "compose", view: 1, text: "ni" },
      { kind: "compose", view: 1, text: "你" },
    ]);
    vi.runAllTimers();
    expect(sent().slice(3)).toEqual([
      { kind: "compose", view: 1, text: "" },
      { kind: "text", text: "你", submit: false, by: "person" },
    ]);
    expect(hole.input.value).toBe("");
  });

  it("sends text that arrives outside a composition as it comes — dictation, the emoji picker", () => {
    typeInto(hole.input, "hello");
    typeInto(hole.input, "😀");
    expect(sent()).toEqual([
      { kind: "text", text: "hello", submit: false, by: "person" },
      { kind: "text", text: "😀", submit: false, by: "person" },
    ]);
    expect(hole.input.value).toBe("");
  });

  it("sends the keys the classifier sends, held from the page when it says so", () => {
    const enter = new KeyboardEvent("keydown", { key: "Enter", keyCode: 13, cancelable: true });
    hole.input.dispatchEvent(enter);
    // A modifier alone is the browser's.
    const shift = new KeyboardEvent("keydown", { key: "Shift", keyCode: 16, cancelable: true });
    hole.input.dispatchEvent(shift);
    expect(sent()).toEqual([{ kind: "key", view: 1, press: { key: "Enter", shift: false, alt: false, ctrl: false, meta: false } }]);
    expect([enter.defaultPrevented, shift.defaultPrevented]).toEqual([true, false]);
  });

  it("reads a paste in the terminal, from the pasteboard, and not in the input", () => {
    const paste = new Event("paste", { cancelable: true });
    hole.input.dispatchEvent(paste);
    expect(sent()).toEqual([{ kind: "pasteboard" }]);
    expect(paste.defaultPrevented).toBe(true);
  });

  it("gives the view its input's focus, and takes it back when the hole goes while it has it", () => {
    hole.input.dispatchEvent(new FocusEvent("focus"));
    hole.input.dispatchEvent(new FocusEvent("blur"));
    hole.input.dispatchEvent(new FocusEvent("focus"));
    letGo();
    // Gone: its input is the terminal's no more.
    typeInto(hole.input, "late");
    expect(sent()).toEqual([
      { kind: "focus", view: 1, on: true },
      { kind: "focus", view: 1, on: false },
      { kind: "focus", view: 1, on: true },
      { kind: "focus", view: 1, on: false },
    ]);
  });

  it("puts the input where the terminal says its caret stands, a cell in size", () => {
    told.tell({ kind: "scale", scale: 2 });
    told.tell({ kind: "cellMetrics", cell: { width: 16, height: 32 } });
    told.tell({ kind: "caret", view: 1, col: 10, row: 3 });
    expect([hole.input.style.left, hole.input.style.top, hole.input.style.width, hole.input.style.height]).toEqual(["80px", "48px", "8px", "16px"]);
    // Another view's caret moves nothing here.
    told.tell({ kind: "caret", view: 2, col: 0, row: 0 });
    expect(hole.input.style.left).toBe("80px");
  });
});
