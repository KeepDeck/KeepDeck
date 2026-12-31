// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import type { SessionId } from "../ipc/generated/lifecycle/SessionId";
import type { CssPoint } from "../ipc/generated/terminal/CssPoint";
import type { Findings } from "../ipc/generated/terminal/Findings";
import type { HoleForm } from "../ipc/generated/terminal/HoleForm";
import type { Input } from "../ipc/generated/terminal/Input";
import type { Layout } from "../ipc/generated/terminal/Layout";
import type { Link } from "../ipc/generated/terminal/Link";
import type { TerminalFact } from "../ipc/generated/terminal/TerminalFact";
import type { ViewTerminal } from "../ipc/generated/terminal/ViewTerminal";
import type { WindowPhase } from "../ipc/generated/window/WindowPhase";
import type { Claim } from "../ipc/terminal";
import type { PersonInput } from "../presentation/hints";
import { heard, NO_FACTS } from "../presentation/terminal/surfaceFacts";

// The terminal core's doors: what the surface sends each terminal, in order,
// and what else it asks of them.
const core = vi.hoisted(() => ({ sent: [] as { session: number; input: Input }[], asked: [] as unknown[][], layouts: [] as Layout[], laid: [] as ViewTerminal[][], link: null as Link | Promise<Link | null> | null }));
vi.mock("../ipc/terminal", () => ({
  inputTerminal: (session: number, input: Input) => {
    core.sent.push({ session, input });
    return Promise.resolve("taken");
  },
  layoutTerminals: (layout: Layout, terminals: ViewTerminal[]) => {
    core.layouts.push(layout);
    core.laid.push(terminals);
    return Promise.resolve();
  },
  copyTerminal: (...args: unknown[]) => {
    core.asked.push(["copy", ...args]);
    return Promise.resolve({ kind: "text", lines: 1, bytes: 1 });
  },
  selectTerminal: (...args: unknown[]) => {
    core.asked.push(["select", ...args]);
    return Promise.resolve("taken");
  },
  claimTerminalWheel: (...args: unknown[]) => {
    core.asked.push(["wheel", ...args]);
    return Promise.resolve();
  },
  terminalLink: (...args: unknown[]) => {
    core.asked.push(["link", ...args]);
    return Promise.resolve(core.link);
  },
  searchTerminal: (...args: unknown[]) => {
    core.asked.push(["search", ...args]);
    return Promise.resolve("taken");
  },
}));

import { createStageGesture, type StageGesture } from "./stageGesture";
import { PRESS } from "./stageGesture.test-support";
import { createStageMeasure, type StageMeasures } from "./stageMeasure";
import { startTerminalSurface, type Hole, type HoleCalls, type PersonHeard, type StageMeasuring, type TerminalSurface } from "./terminalSurface";
import { createTerminalRetention } from "./terminalRetention";
import { NO_CALLS } from "./terminalSurface.test-support";
import type { TerminalWindow } from "./terminalWindow";
import { createWindowPhase, SHELL_HEIGHT, SHELL_WIDTH, type WindowPhaseOnPage } from "./windowPhase";

/** A page life's terminals as the surface reads them, their facts told by
 * the case — the claim's answer, unless a case gives one, never in, so the
 * surface lays nothing out. */
function windowTold(answer: Promise<Claim | null> = new Promise(() => {})) {
  let facts = NO_FACTS;
  const listeners = new Set<(fact: TerminalFact) => void>();
  const terminals: TerminalWindow = {
    claim: () => answer,
    claimed: () => answer,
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

/** A divider's gesture as the runtime makes it, over doors that never
 * answer, on a stage measured: it holds every terminal's size from its
 * start until it is called off. */
function gestureOf(): StageGesture {
  const measured = createStageMeasure();
  measured.set({ area: { width: 1000, height: 700 }, n: null });
  const never = () => new Promise<never>(() => {});
  return createStageGesture({ track: never, frame: never, zones: never, stage: { shape: never }, measure: measured });
}

/** What the surface measures the stage by and for, as the runtime makes
 * them: the window's phase on the page — never started, so it says no
 * settled window — the stage's measure, and the divider's `gesture`. */
function stageOf(gesture: StageGesture = gestureOf()): StageMeasuring {
  return { phase: createWindowPhase({ subscribe: () => Promise.resolve() }), measure: createStageMeasure(), gesture };
}

/** Told of no input a hole hands its agent: for a case that reads none. */
const NOBODY: PersonHeard = { heard() {} };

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

/** A key event of `type`, as WebKit gives it — a keypress with the
 * `charCode` it types: happy-dom's KeyboardEvent takes no `charCode`. */
function keyed(type: "keydown" | "keypress", init: KeyboardEventInit, charCode = 0): KeyboardEvent {
  return Object.defineProperty(new KeyboardEvent(type, { cancelable: true, ...init }), "charCode", { value: charCode });
}

/** Put `data` into the input as a browser does: its value, then `input` of
 * `inputType` — typing, unless said. */
function typeInto(input: HTMLTextAreaElement, data: string, inputType = "insertText"): void {
  input.value += data;
  input.dispatchEvent(new InputEvent("input", { inputType, data }));
}

describe("the terminal surface's holes, their text input", () => {
  let surface: TerminalSurface;
  let told: ReturnType<typeof windowTold>;
  let hole: { element: HTMLElement; input: HTMLTextAreaElement };
  let found: number;
  let findings: Findings[];
  let held: Hole;
  let letGo: () => void;
  /** The input the surface told it handed the agent, in order. */
  let person: PersonInput[];

  beforeEach(() => {
    vi.useFakeTimers();
    core.sent.splice(0);
    core.asked.splice(0);
    document.body.innerHTML = "";
    told = windowTold();
    hole = holeElement();
    found = 0;
    findings = [];
    person = [];
    surface = startTerminalSurface(told.terminals, stageOf(), { heard: (input) => person.push(input) });
    held = surface.hole(hole.element, SESSION, { ...NO_CALLS, find: () => (found += 1), found: (said) => findings.push(said) });
    letGo = held.release;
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
      { kind: "text", text: "你", submit: false, by: "person", view: 1 },
    ]);
    expect(hole.input.value).toBe("");
  });

  it("sends text that arrives outside a composition as it comes — dictation, the emoji picker", () => {
    typeInto(hole.input, "hello");
    typeInto(hole.input, "😀");
    typeInto(hole.input, "world", "insertReplacementText");
    expect(sent()).toEqual([
      { kind: "text", text: "hello", submit: false, by: "person", view: 1 },
      { kind: "text", text: "😀", submit: false, by: "person", view: 1 },
      { kind: "text", text: "world", submit: false, by: "person", view: 1 },
    ]);
    expect(hole.input.value).toBe("");
  });

  it("drops what an undo or a drop puts in the input, sending none of it", () => {
    typeInto(hole.input, "你好", "historyUndo");
    expect(hole.input.value).toBe("");
    typeInto(hole.input, "/tmp/x", "insertFromDrop");
    expect([sent(), hole.input.value]).toEqual([[], ""]);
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

  it("copies the view's selection on Cmd+C and a copy while the view says it selects, and selects all on Cmd+A", () => {
    const key = (code: string, key: string) => new KeyboardEvent("keydown", { code, key, keyCode: key.toUpperCase().charCodeAt(0), metaKey: true, cancelable: true });
    const copied = () => core.asked.filter(([door]) => door === "copy");
    // Nothing selected: Cmd+C is any Cmd chord, and a copy is the page's.
    const early = key("KeyC", "c");
    hole.input.dispatchEvent(early);
    const pageCopy = new Event("copy", { cancelable: true });
    hole.input.dispatchEvent(pageCopy);
    expect([early.defaultPrevented, pageCopy.defaultPrevented, copied()]).toEqual([false, false, []]);
    expect(sent()).toHaveLength(1);

    told.tell({ kind: "selected", view: 1, has: true });
    // Another view's selection is not this one's.
    told.tell({ kind: "selected", view: 2, has: false });
    const chord = key("KeyC", "с");
    hole.input.dispatchEvent(chord);
    const menuCopy = new Event("copy", { cancelable: true });
    hole.input.dispatchEvent(menuCopy);
    expect(copied()).toEqual([
      ["copy", SESSION, 1],
      ["copy", SESSION, 1],
    ]);
    expect([chord.defaultPrevented, menuCopy.defaultPrevented]).toEqual([true, true]);
    expect(sent()).toHaveLength(1);

    told.tell({ kind: "selected", view: 1, has: false });
    hole.input.dispatchEvent(new Event("copy", { cancelable: true }));
    expect(copied()).toHaveLength(2);

    const all = key("KeyA", "a");
    hole.input.dispatchEvent(all);
    expect(core.asked[core.asked.length - 1]).toEqual(["select", SESSION, 1, "all"]);
    expect(all.defaultPrevented).toBe(true);
  });

  it("opens the hole's find on Cmd+F, by its physical key, sending the terminal nothing", () => {
    const chord = (key: string, init: KeyboardEventInit = {}) => new KeyboardEvent("keydown", { code: "KeyF", key, keyCode: 70, metaKey: true, cancelable: true, ...init });
    const find = chord("а");
    hole.input.dispatchEvent(find);
    expect([found, find.defaultPrevented, sent()]).toEqual([1, true, []]);
    // ⌃⌘F is the system's full screen: sent, and left to it.
    const fullScreen = chord("f", { ctrlKey: true });
    hole.input.dispatchEvent(fullScreen);
    expect([found, fullScreen.defaultPrevented, sent()]).toEqual([1, false, [{ kind: "key", view: 1, press: expect.objectContaining({ ctrl: true, meta: true }) }]]);
  });

  it("searches in the hole's view, in order, and nowhere once the hole is let go", () => {
    held.search({ kind: "find", query: "файл", options: { matchCase: false, regex: false, wholeWord: true }, offered: true, asked: 1 });
    held.search({ kind: "older" });
    letGo();
    held.search({ kind: "end" });
    expect(core.asked).toEqual([
      ["search", SESSION, 1, { kind: "find", query: "файл", options: { matchCase: false, regex: false, wholeWord: true }, offered: true, asked: 1 }],
      ["search", SESSION, 1, { kind: "older" }],
    ]);
  });

  it("hands what its view says its search finds to the hole, nothing of another view's, and nothing once let go", () => {
    const counted: Findings = { kind: "counted", asked: 1, query: "файл", count: 2, current: 1, scanning: false, incomplete: false };
    told.tell({ kind: "found", view: 1, findings: counted });
    told.tell({ kind: "found", view: 2, findings: { kind: "ended", asked: 1 } });
    letGo();
    told.tell({ kind: "found", view: 1, findings: { kind: "ended", asked: 1 } });
    expect(findings).toEqual([counted]);
  });

  it("reads a paste in the terminal, from the pasteboard, and not in the input", () => {
    const paste = new Event("paste", { cancelable: true });
    hole.input.dispatchEvent(paste);
    expect(sent()).toEqual([{ kind: "pasteboard", view: 1 }]);
    expect(paste.defaultPrevented).toBe(true);
  });

  it("hands an already focused input to its new view when React reattaches the same element", () => {
    hole.input.focus();
    letGo();
    letGo = surface.hole(hole.element, SESSION, NO_CALLS).release;
    typeInto(hole.input, "ls");
    hole.input.blur();
    expect(sent()).toEqual([
      { kind: "focus", view: 1, on: true },
      { kind: "focus", view: 1, on: false },
      { kind: "focus", view: 2, on: true },
      { kind: "text", text: "ls", submit: false, by: "person", view: 2 },
      { kind: "focus", view: 2, on: false },
    ]);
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

  it("tells each key it sends the agent, Cmd held or not, and sends it all the same", () => {
    // A letter: its keydown waits, its keypress carries it — told once.
    const down = keyed("keydown", { code: "KeyA", key: "a", keyCode: 65 });
    hole.input.dispatchEvent(down);
    expect(person).toEqual([]);
    const press = keyed("keypress", { code: "KeyA", key: "a", keyCode: 97 }, 97);
    hole.input.dispatchEvent(press);
    expect(person).toEqual([{ kind: "key", meta: false }]);
    expect(sent()).toEqual([{ kind: "key", view: 1, press: expect.objectContaining({ text: "a", meta: false }) }]);
    expect(press.defaultPrevented).toBe(true);

    // A named key, Enter and an arrow, and one with Cmd held.
    for (const [key, keyCode] of [
      ["Enter", 13],
      ["ArrowUp", 38],
    ] as const) {
      hole.input.dispatchEvent(keyed("keydown", { key, keyCode }));
    }
    hole.input.dispatchEvent(keyed("keydown", { key: "ArrowLeft", keyCode: 37, metaKey: true }));
    // A Cmd chord the classifier sends and leaves to the app.
    const chord = keyed("keydown", { code: "KeyK", key: "k", keyCode: 75, metaKey: true });
    hole.input.dispatchEvent(chord);
    expect(person.slice(1)).toEqual([
      { kind: "key", meta: false },
      { kind: "key", meta: false },
      { kind: "key", meta: true },
      { kind: "key", meta: true },
    ]);
    expect(sent().slice(1).map((input) => (input.kind === "key" ? [input.press.key, input.press.meta] : input.kind))).toEqual([
      ["Enter", false],
      ["Up", false],
      ["Left", true],
      [expect.anything(), true],
    ]);
    expect(chord.defaultPrevented).toBe(false);
  });

  it("tells the text it sends the agent, and a composition as it begins", () => {
    typeInto(hole.input, "hello");
    expect(person).toEqual([{ kind: "text" }]);
    hole.input.dispatchEvent(composition("compositionstart", ""));
    expect(person).toEqual([{ kind: "text" }, { kind: "text" }]);
    hole.input.value = "你";
    hole.input.dispatchEvent(composition("compositionend", "你"));
    vi.runAllTimers();
    expect(person).toEqual([{ kind: "text" }, { kind: "text" }, { kind: "text" }]);
    // What an undo puts in is sent nowhere, and told no one.
    typeInto(hole.input, "x", "historyUndo");
    expect(person).toHaveLength(3);
  });

  it("tells nothing of what gives the agent no key: a copy, a select all, a find, a paste, a modifier alone", () => {
    told.tell({ kind: "selected", view: 1, has: true });
    hole.input.dispatchEvent(keyed("keydown", { code: "KeyC", key: "c", keyCode: 67, metaKey: true }));
    hole.input.dispatchEvent(new Event("copy", { cancelable: true }));
    hole.input.dispatchEvent(keyed("keydown", { code: "KeyA", key: "a", keyCode: 65, metaKey: true }));
    hole.input.dispatchEvent(keyed("keydown", { code: "KeyF", key: "f", keyCode: 70, metaKey: true }));
    hole.input.dispatchEvent(new Event("paste", { cancelable: true }));
    hole.input.dispatchEvent(keyed("keydown", { key: "Shift", keyCode: 16 }));
    expect(person).toEqual([]);
    expect(found).toBe(1);
    expect(sent()).toEqual([{ kind: "pasteboard", view: 1 }]);
  });
});

describe("the terminal surface's holes, the pointer and the wheel over them", () => {
  let told: ReturnType<typeof windowTold>;
  let hole: { element: HTMLElement; input: HTMLTextAreaElement };
  let letGo: () => void;
  let frames: Map<number, FrameRequestCallback>;
  let captured: number[];
  let opened: [Link, CssPoint][];
  let hinted: CssPoint[];

  /** Run the frames asked for so far. */
  const frame = () => {
    const due = [...frames.values()];
    frames.clear();
    for (const run of due) run(0);
  };
  const pointed = () => sent().flatMap((input) => (input.kind === "pointer" ? [input.pointer] : []));
  const mouse = (type: string, init: MouseEventInit) => new MouseEvent(type, { cancelable: true, ...init });
  const pointer = (type: string, init: PointerEventInit) => new PointerEvent(type, { pointerId: 1, ...init });
  const NONE = { shift: false, alt: false, ctrl: false, meta: false };
  /** A wheel event at a point, as WebKit gives it: happy-dom's WheelEvent
   * is no MouseEvent and has no point. */
  const wheel = (clientX: number, clientY: number) =>
    Object.defineProperties(new WheelEvent("wheel", { deltaY: 4, cancelable: true }), { clientX: { value: clientX }, clientY: { value: clientY } });

  beforeEach(() => {
    core.sent.splice(0);
    core.asked.splice(0);
    document.body.innerHTML = "";
    frames = new Map();
    let next = 1;
    vi.stubGlobal("requestAnimationFrame", (run: FrameRequestCallback) => {
      frames.set(next, run);
      return next++;
    });
    vi.stubGlobal("cancelAnimationFrame", (id: number) => frames.delete(id));
    told = windowTold();
    hole = holeElement();
    // The hole's box stands at (100, 50) on the page.
    hole.element.getBoundingClientRect = () => DOMRect.fromRect({ x: 100, y: 50, width: 400, height: 200 });
    captured = [];
    hole.element.setPointerCapture = (id: number) => void captured.push(id);
    opened = [];
    hinted = [];
    const calls: HoleCalls = { ...NO_CALLS, open: (link, at) => opened.push([link, at]), hint: (at) => hinted.push(at) };
    core.link = null;
    letGo = startTerminalSurface(told.terminals, stageOf(), NOBODY).hole(hole.element, SESSION, calls).release;
  });

  afterEach(() => {
    letGo();
    vi.unstubAllGlobals();
  });

  it("sends a press at once, from the hole's corner, with its clicks — the hole's input focused and nothing left to the page", () => {
    hole.element.dispatchEvent(pointer("pointerdown", { clientX: 110, clientY: 70, button: 0, buttons: 1 }));
    const press = mouse("mousedown", { clientX: 110, clientY: 70, button: 0, buttons: 1, detail: 2, shiftKey: true });
    hole.element.dispatchEvent(press);
    expect(pointed()).toEqual([{ at: { x: 10, y: 20 }, button: "left", action: "down", clicks: 2, mods: { ...NONE, shift: true } }]);
    expect(press.defaultPrevented).toBe(true);
    expect(document.activeElement).toBe(hole.input);
    expect(captured).toEqual([1]);
  });

  it("sends at most one move a frame, the last, out of the hole too, and the move before a release first", () => {
    hole.element.dispatchEvent(mouse("mousedown", { clientX: 110, clientY: 70, button: 0, buttons: 1, detail: 1 }));
    hole.element.dispatchEvent(pointer("pointermove", { clientX: 120, clientY: 70, buttons: 1 }));
    hole.element.dispatchEvent(pointer("pointermove", { clientX: 130, clientY: 70, buttons: 1 }));
    expect(pointed()).toHaveLength(1);
    frame();
    // Held, the pointer moves out of the hole and still reaches its view.
    hole.element.dispatchEvent(pointer("pointermove", { clientX: 90, clientY: 300, buttons: 1 }));
    hole.element.dispatchEvent(pointer("pointerup", { clientX: 90, clientY: 300, button: 0, buttons: 0 }));
    expect(pointed().map(({ at, button, action }) => [action, button, at.x, at.y])).toEqual([
      ["down", "left", 10, 20],
      ["move", "left", 30, 20],
      ["move", "left", -10, 250],
      ["up", "left", -10, 250],
    ]);
    // The move sent with the release is owed no frame.
    frame();
    expect(pointed()).toHaveLength(4);
  });

  it("moves a hover, and moves the pointer out of the hole as it leaves, at once — onto what covers the hole too", () => {
    hole.element.dispatchEvent(pointer("pointermove", { clientX: 150, clientY: 60 }));
    frame();
    hole.element.dispatchEvent(pointer("pointerleave", { clientX: 520, clientY: 60 }));
    // Onto a bar over the hole's top right: its point is still in the box.
    hole.element.dispatchEvent(pointer("pointermove", { clientX: 470, clientY: 100 }));
    hole.element.dispatchEvent(pointer("pointerleave", { clientX: 480, clientY: 80 }));
    expect(pointed().map(({ at, button, action }) => [action, button, at.x, at.y])).toEqual([
      ["move", "none", 50, 10],
      ["move", "none", 420, 10],
      ["move", "none", 370, 50],
      ["move", "none", 401, 30],
    ]);
    frame();
    expect(pointed()).toHaveLength(4);
  });

  it("shows the cursor its view says the pointer shows there, text until it says one", () => {
    expect(hole.element.style.cursor).toBe("text");
    told.tell({ kind: "hover", view: 1, cursor: "pointer", link: true });
    expect(hole.element.style.cursor).toBe("pointer");
    told.tell({ kind: "hover", view: 2, cursor: "crosshair", link: false });
    told.tell({ kind: "hover", view: 1, cursor: "text", link: false });
    expect(hole.element.style.cursor).toBe("text");
  });

  it("opens the link its view finds under a Cmd-click, which the view hears nothing of", async () => {
    core.link = { kind: "url", target: "https://a.b/c" };
    told.tell({ kind: "hover", view: 1, cursor: "pointer", link: true });
    hole.element.dispatchEvent(mouse("mousedown", { clientX: 130, clientY: 60, button: 0, buttons: 1, detail: 1, metaKey: true }));
    hole.element.dispatchEvent(pointer("pointermove", { clientX: 140, clientY: 60, buttons: 1, metaKey: true }));
    frame();
    hole.element.dispatchEvent(pointer("pointerup", { clientX: 140, clientY: 60, button: 0, buttons: 0, metaKey: true }));
    await vi.waitFor(() => expect(opened).toHaveLength(1));
    expect(opened).toEqual([[{ kind: "url", target: "https://a.b/c" }, { x: 30, y: 10 }]]);
    expect(core.asked).toEqual([["link", SESSION, 1, { x: 30, y: 10 }]]);
    expect(pointed()).toEqual([]);
    // Nothing there by the time it asks: nothing opens.
    core.link = null;
    hole.element.dispatchEvent(mouse("mousedown", { clientX: 300, clientY: 60, button: 0, buttons: 1, detail: 1, metaKey: true }));
    await vi.waitFor(() => expect(core.asked).toHaveLength(2));
    await Promise.resolve();
    expect(opened).toHaveLength(1);
  });

  it("opens only the newer of two links when the older answer comes late, and neither once let go", async () => {
    const answers: ((link: Link | null) => void)[] = [];
    const click = () => {
      core.link = new Promise((resolve) => answers.push(resolve));
      hole.element.dispatchEvent(mouse("mousedown", { clientX: 130, clientY: 60, button: 0, buttons: 1, detail: 1, metaKey: true }));
    };
    const answer = async (at: number, target: string | null) => {
      answers[at](target === null ? null : { kind: "path", target });
      await Promise.resolve();
    };
    told.tell({ kind: "hover", view: 1, cursor: "pointer", link: true });
    click();
    click();
    await answer(1, "second");
    await answer(0, "first");
    // A later click that finds nothing leaves the earlier one its link.
    click();
    click();
    await answer(3, null);
    await answer(2, "third");
    click();
    letGo();
    await answer(4, "gone");
    expect(opened.map(([link]) => link.target)).toEqual(["second", "third"]);
  });

  it("sends a Cmd-press where its view says no link is to the view, as any press", () => {
    hole.element.dispatchEvent(mouse("mousedown", { clientX: 130, clientY: 60, button: 0, buttons: 1, detail: 1, metaKey: true }));
    expect(pointed()).toEqual([{ at: { x: 30, y: 10 }, button: "left", action: "down", clicks: 1, mods: { ...NONE, meta: true } }]);
    expect(core.asked).toEqual([]);
  });

  it("releases a press whose pointer was cancelled, or lost its capture, once", () => {
    const actions = () => pointed().map(({ action, button }) => [action, button]);
    for (const lost of ["pointercancel", "lostpointercapture"]) {
      core.sent.splice(0);
      hole.element.dispatchEvent(mouse("mousedown", { clientX: 110, clientY: 70, button: 0, buttons: 1, detail: 1 }));
      hole.element.dispatchEvent(pointer(lost, { clientX: 120, clientY: 70, button: -1, buttons: 0 }));
      expect(actions(), lost).toEqual([
        ["down", "left"],
        ["up", "left"],
      ]);
    }
    // The capture a cancelled pointer loses after it releases nothing more.
    hole.element.dispatchEvent(pointer("lostpointercapture", { clientX: 120, clientY: 70, button: -1, buttons: 0 }));
    expect(pointed()).toHaveLength(2);
    // Nor does the capture a release as usual loses after it.
    hole.element.dispatchEvent(mouse("mousedown", { clientX: 110, clientY: 70, button: 0, buttons: 1, detail: 1 }));
    hole.element.dispatchEvent(pointer("pointerup", { clientX: 110, clientY: 70, button: 0, buttons: 0 }));
    hole.element.dispatchEvent(pointer("lostpointercapture", { clientX: 110, clientY: 70, button: -1, buttons: 0 }));
    expect(pointed()).toHaveLength(4);
  });

  it("tells a plain click where its view says a link is how to open it, the press its view's all the same", () => {
    hole.element.dispatchEvent(mouse("mousedown", { clientX: 130, clientY: 60, button: 0, buttons: 1, detail: 1 }));
    told.tell({ kind: "hover", view: 1, cursor: "pointer", link: true });
    hole.element.dispatchEvent(mouse("mousedown", { clientX: 135, clientY: 62, button: 0, buttons: 1, detail: 1 }));
    expect(hinted).toEqual([{ x: 35, y: 12 }]);
    expect(pointed().map(({ action }) => action)).toEqual(["down", "down"]);
    told.tell({ kind: "hover", view: 1, cursor: "text", link: false });
    hole.element.dispatchEvent(mouse("mousedown", { clientX: 135, clientY: 62, button: 0, buttons: 1, detail: 1 }));
    expect(hinted).toHaveLength(1);
  });

  it("claims the window's scroll gesture for the view at most once a frame, at the pointer's last point, and keeps the wheel from the page", () => {
    const first = wheel(110, 70);
    hole.element.dispatchEvent(first);
    hole.element.dispatchEvent(wheel(140, 90));
    expect(core.asked).toEqual([]);
    frame();
    hole.element.dispatchEvent(wheel(150, 95));
    frame();
    expect(core.asked).toEqual([
      ["wheel", 1, { x: 40, y: 40 }],
      ["wheel", 1, { x: 50, y: 45 }],
    ]);
    expect(first.defaultPrevented).toBe(true);
  });

  it("sends nothing more once the hole is let go", () => {
    hole.element.dispatchEvent(pointer("pointermove", { clientX: 150, clientY: 60 }));
    hole.element.dispatchEvent(wheel(110, 70));
    letGo();
    frame();
    hole.element.dispatchEvent(mouse("mousedown", { clientX: 110, clientY: 70, button: 0, detail: 1 }));
    expect([pointed(), core.asked]).toEqual([[], []]);
  });
});

describe("the terminal surface's frame", () => {
  let told: ReturnType<typeof windowTold>;
  let hole: { element: HTMLElement; input: HTMLTextAreaElement };
  let surface: TerminalSurface;
  let held: Hole;
  let gesture: StageGesture;
  let frames: FrameRequestCallback[];

  /** Run the frames asked for so far. */
  const frame = () => {
    for (const run of frames.splice(0)) run(0);
  };
  /** Each layout sent, as the views it lists and whether each takes input. */
  const laid = () => core.laid.map((terminals) => terminals.map(({ view, input }) => [view, input]));

  beforeEach(async () => {
    core.layouts.splice(0);
    core.laid.splice(0);
    document.body.innerHTML = "";
    frames = [];
    vi.stubGlobal("requestAnimationFrame", (run: FrameRequestCallback) => frames.push(run));
    told = windowTold(Promise.resolve({ kind: "claimed", marker: { width: 4, height: 4, period: 8 } }));
    told.tell({ kind: "scale", scale: 2 });
    told.tell({ kind: "cellMetrics", cell: { width: 16, height: 32 } });
    hole = holeElement();
    // Shown, as WebKit computes it: happy-dom computes no visibility.
    hole.element.style.visibility = "visible";
    hole.element.getBoundingClientRect = () => DOMRect.fromRect({ x: 100, y: 50, width: 400, height: 200 });
    gesture = gestureOf();
    surface = startTerminalSurface(told.terminals, stageOf(gesture), NOBODY);
    held = surface.hole(hole.element, SESSION, NO_CALLS);
    // The claim's answer is in: the first frame lays the hole out.
    await Promise.resolve();
    frame();
  });

  afterEach(() => {
    held.release();
    vi.unstubAllGlobals();
  });

  it("lays its hole out taking input until it says otherwise, and anew each time it says, in the same view", () => {
    held.input(false);
    frame();
    held.input(false);
    frame();
    held.input(true);
    frame();
    expect(laid()).toEqual([[[1, true]], [[1, false]], [[1, true]]]);
  });

  it("lays its hole out of no form until it says one, and anew each time it says another, in the same view", () => {
    const half: HoleForm = { widthOf: 0.5, widthPx: -6, heightOf: 1, heightPx: -34 };
    held.form(half);
    frame();
    held.form(half);
    frame();
    held.form(null);
    frame();
    expect(core.laid.map((terminals) => terminals.map(({ view, form }) => [view, form]))).toEqual([[[1, null]], [[1, half]], [[1, null]]]);
  });

  it("lays its holes out held while a divider's gesture holds every terminal's size, each change of the hold asking a frame of its own", () => {
    gesture.start(PRESS);
    frame();
    gesture.cancel();
    frame();
    expect(core.layouts.map((layout) => layout.held)).toEqual([false, true, false]);
  });

  it("tells the core a hole let go once, in the next layout — shown or hidden — and never a hole only hidden", () => {
    const gone = () => core.layouts.map((layout) => layout.gone);
    /** Something on the page moved: the frame it asks for run. */
    const moved = () => {
      window.dispatchEvent(new Event("resize"));
      frame();
    };
    const other = holeElement();
    other.element.style.visibility = "visible";
    other.element.getBoundingClientRect = () => DOMRect.fromRect({ x: 600, y: 50, width: 400, height: 200 });
    const second = surface.hole(other.element, 8, NO_CALLS);
    frame();
    // Only hidden — a dock tab not shown: laid out no more, never let go.
    other.element.style.visibility = "hidden";
    moved();
    // Let go while hidden: nothing on the page moves, and it is told all
    // the same — once.
    second.release();
    second.release();
    frame();
    moved();
    // The first hole, shown, let go.
    held.release();
    frame();
    expect(laid()).toEqual([[[1, true]], [[1, true], [2, true]], [[1, true]], [[1, true]], []]);
    expect(gone()).toEqual([[], [], [], [2], [1]]);
  });

  it("detaches a plugin log without Gone, rejects stale input and releases its view once", async () => {
    const owner = createTerminalRetention("workspace", true);
    const open = vi.fn();
    const log = () => {
      const row = holeElement();
      row.element.style.visibility = "visible";
      row.element.getBoundingClientRect = () => DOMRect.fromRect({ x: 600, y: 50, width: 400, height: 200 });
      return { ...row, hole: surface.hole(row.element, 8, { ...NO_CALLS, open }, owner) };
    };
    const first = log();
    first.hole.input(true);
    frame();
    told.tell({ kind: "selected", view: 2, has: true });
    told.tell({ kind: "hover", view: 2, cursor: "pointer", link: true });
    core.link = { kind: "url", target: "https://a.b/c" };
    core.asked.splice(0);
    first.element.dispatchEvent(new MouseEvent("mousedown", { button: 0, buttons: 1, detail: 1, metaKey: true }));
    expect(core.asked[0]).toMatchObject(["link", 8, 2, expect.anything()]);
    first.hole.search({ kind: "find", query: "a", options: { matchCase: false, regex: false, wholeWord: true }, offered: true, asked: 1 });
    first.input.dispatchEvent(composition("compositionstart", "a"));
    typeInto(first.input, "late");
    first.input.dispatchEvent(composition("compositionend", "late"));
    owner.hide();
    expect(core.asked[core.asked.length - 1]).toEqual(["search", 8, 2, { kind: "end" }]);
    told.tell({ kind: "selected", view: 2, has: false });
    expect(document.activeElement).not.toBe(first.input);
    frame();
    owner.update(true);
    const next = log();
    first.hole.release();
    first.hole.input(true);
    first.hole.search({ kind: "older" });
    core.sent.splice(0);
    for (const field of [first.input, next.input]) {
      field.dispatchEvent(keyed("keydown", { key: "Enter", keyCode: 13 }));
      typeInto(field, "no");
      field.dispatchEvent(new Event("paste", { cancelable: true }));
      field.dispatchEvent(composition("compositionstart", "no"));
      field.dispatchEvent(composition("compositionend", "no"));
    }
    await Promise.resolve();
    expect(open).not.toHaveBeenCalled();
    expect(core.sent).toEqual([]);
    next.input.dispatchEvent(new Event("copy", { cancelable: true }));
    expect(core.asked.slice(3)).toEqual([]);
    told.tell({ kind: "selected", view: 2, has: true });
    next.input.dispatchEvent(new Event("copy", { cancelable: true }));
    expect(core.asked.slice(3)).toEqual([["copy", 8, 2]]);
    frame();
    expect(laid()).toEqual([[[1, true]], [[1, true], [2, true]], [[1, true]], [[1, true], [2, false]]]);
    next.hole.input(true);
    typeInto(next.input, "yes");
    expect(core.sent).toMatchObject([{ session: 8, input: { kind: "text", text: "yes", view: 2 } }]);
    owner.update(false);
    typeInto(next.input, "revoked");
    expect(core.sent).toHaveLength(1);
    next.hole.release();
    owner.release(8);
    owner.dispose();
    frame();
    expect(core.layouts.flatMap(({ gone }) => gone)).toEqual([2]);
    core.link = null;
  });

  it("revokes a covered find field and keeps a visible neighbor interactive", () => {
    const stage = document.body.appendChild(document.createElement("main"));
    stage.className = "deck__stage";
    stage.getBoundingClientRect = () => DOMRect.fromRect({ x: 0, y: 0, width: 900, height: 600 });
    const dock = document.body.appendChild(document.createElement("aside"));
    dock.className = "dock--floating";
    const slide = (x: number) => {
      dock.getBoundingClientRect = () => DOMRect.fromRect({ x, y: 0, width: 900 - x, height: 600 });
      window.dispatchEvent(new Event("resize"));
      frame();
    };
    stage.append(hole.element);
    const right = holeElement();
    stage.append(right.element);
    right.element.style.visibility = "visible";
    right.element.getBoundingClientRect = () => DOMRect.fromRect({ x: 560, y: 50, width: 300, height: 200 });
    const bar = stage.appendChild(document.createElement("div"));
    const field = bar.appendChild(document.createElement("input"));
    const other = surface.hole(right.element, 8, { ...NO_CALLS, findBar: () => bar });
    field.focus();
    slide(520);
    expect(document.activeElement === field).toBe(false);
    expect(bar.hasAttribute("inert")).toBe(true);
    expect(right.element.hasAttribute("inert")).toBe(true);
    expect(hole.element.hasAttribute("inert")).toBe(false);
    expect(laid().slice(-1)[0]).toEqual([[1, true]]);
    slide(890);
    expect(document.activeElement === field).toBe(true);
    slide(520);
    hole.input.focus();
    slide(890);
    expect(document.activeElement === hole.input).toBe(true);
    other.release();
  });

  it("tells a hole each time its view could not be taken where it was sent, of its own terminal alone, while it is shown and that terminal lasts", () => {
    const other = holeElement();
    other.element.style.visibility = "visible";
    other.element.getBoundingClientRect = () => DOMRect.fromRect({ x: 600, y: 50, width: 400, height: 200 });
    let heardOf = 0;
    const second = surface.hole(other.element, 8, { ...NO_CALLS, unreached: () => (heardOf += 1) });
    /** How many times the hole hears that `session`'s `view` was not. */
    const unreached = (session: SessionId, view: number) => {
      const before = heardOf;
      told.tell({ kind: "unreached", session, view });
      return heardOf - before;
    };
    /** The hole shown or hidden, in a frame of its own. */
    const show = (visibility: "visible" | "hidden") => {
      other.element.style.visibility = visibility;
      window.dispatchEvent(new Event("resize"));
      frame();
    };
    expect(unreached(8, 2), "not laid out yet").toBe(0);
    frame();
    expect([unreached(8, 2), unreached(8, 2)]).toEqual([1, 1]);
    // Another view's, and one the view shows no more — a page life before
    // counted its views from the first too.
    expect([unreached(SESSION, 1), unreached(SESSION, 2)]).toEqual([0, 0]);
    show("hidden");
    expect(unreached(8, 2), "hidden").toBe(0);
    show("visible");
    expect(unreached(8, 2), "shown again").toBe(1);
    told.tell({ kind: "fell", session: 8 });
    expect(unreached(8, 2), "its terminal fell").toBe(0);
    second.release();
  });

  it("cuts the dock's floor where a terminal shows in the dock, in the frame that cuts the stage and lays them out", () => {
    /** `element` measured at `box`. */
    const at = (element: Element, box: { x: number; y: number; width: number; height: number }) => {
      element.getBoundingClientRect = () => DOMRect.fromRect(box);
    };
    document.body.insertAdjacentHTML("beforeend", `<div class="deck__stage"></div><aside class="dock dock--floating"><div class="dock__floor"></div><div class="dock__body"></div></aside>`);
    const [stage, dock, floor, body] = [".deck__stage", ".dock", ".dock__floor", ".dock__body"].map((selector) => present(document.querySelector<HTMLElement>(selector), selector));
    at(stage, { x: 0, y: 0, width: 1000, height: 800 });
    at(dock, { x: 660, y: 0, width: 340, height: 800 });
    at(floor, { x: 661, y: 0, width: 339, height: 800 });
    // A pane's hole on the stage, partly under the dock: the dock cuts it,
    // and it cuts nothing of the floor.
    stage.append(hole.element);
    at(hole.element, { x: 560, y: 600, width: 200, height: 150 });
    const docked = holeElement();
    body.append(docked.element);
    docked.element.style.visibility = "visible";
    at(docked.element, { x: 673, y: 100, width: 315, height: 400 });
    const second = surface.hole(docked.element, 8, NO_CALLS);
    frame();
    expect(stage.style.clipPath).toBe("inset(0px 340px 0px 0px)");
    expect(floor.style.clipPath).toBe("polygon(evenodd, 0px 0px, 339px 0px, 339px 800px, 0px 800px, 0px 0px, 12px 100px, 327px 100px, 327px 500px, 12px 500px, 12px 100px, 0px 0px)");
    expect(laid().slice(-1)[0]).toEqual([
      [1, true],
      [2, true],
    ]);
    // A hover may hide the whole pane. Give its keyboard back when it
    // returns, unless the user has moved on to another control.
    const slide = (x: number) => {
      at(dock, { x, y: 0, width: 1000 - x, height: 800 });
      window.dispatchEvent(new Event("resize"));
      frame();
    };
    hole.input.focus();
    slide(500);
    expect(document.activeElement === hole.input).toBe(false);
    slide(660);
    expect(document.activeElement === hole.input).toBe(true);
    slide(500);
    docked.input.focus();
    slide(660);
    expect(document.activeElement === docked.input).toBe(true);
    // A pane selected under the dock had no focus for the cover to save.
    // The control that sent the request can still own focus until it lands.
    slide(500);
    const opener = document.body.appendChild(document.createElement("button"));
    opener.focus();
    surface.coveredFocus?.(hole.input, "take");
    slide(660);
    expect(document.activeElement === hole.input).toBe(true);
    slide(500);
    surface.coveredFocus?.(hole.input, "take");
    surface.coveredFocus?.(hole.input, "release");
    slide(660);
    expect(document.activeElement === hole.input).toBe(false);
    // A newer owner cancels the request even if it leaves before the frame.
    slide(500);
    surface.coveredFocus?.(hole.input, "take");
    docked.input.focus();
    docked.input.blur();
    slide(660);
    expect(document.activeElement === hole.input).toBe(false);
    // Its terminal gone, the floor is whole again.
    second.release();
    frame();
    expect(floor.style.clipPath).toBe("");
  });
});

describe("the terminal surface before its claim is answered", () => {
  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it("tells the core no hole let go before the claim answered: no layout listed it, and none will", async () => {
    core.layouts.splice(0);
    core.laid.splice(0);
    document.body.innerHTML = "";
    const frames: FrameRequestCallback[] = [];
    vi.stubGlobal("requestAnimationFrame", (run: FrameRequestCallback) => frames.push(run));
    let answer: (claim: Claim) => void = () => {};
    const told = windowTold(new Promise<Claim>((resolve) => (answer = resolve)));
    told.tell({ kind: "scale", scale: 2 });
    told.tell({ kind: "cellMetrics", cell: { width: 16, height: 32 } });
    const surface = startTerminalSurface(told.terminals, stageOf(), NOBODY);
    /** A hole shown at `x`. */
    const shown = (x: number) => {
      const { element } = holeElement();
      element.style.visibility = "visible";
      element.getBoundingClientRect = () => DOMRect.fromRect({ x, y: 50, width: 400, height: 200 });
      return element;
    };
    // View 1, mounted and taken out again — as a page's first render may —
    // before the claim answers; view 2 stays.
    surface.hole(shown(100), SESSION, NO_CALLS).release();
    const stays = surface.hole(shown(600), SESSION, NO_CALLS);
    answer({ kind: "claimed", marker: { width: 4, height: 4, period: 8 } });
    await Promise.resolve();
    for (const run of frames.splice(0)) run(0);
    expect(core.layouts.map((layout) => [layout.shown.map(({ view }) => view), layout.gone])).toEqual([[[2], []]]);
    // Let go once claimed: told.
    stays.release();
    for (const run of frames.splice(0)) run(0);
    expect(core.layouts.map((layout) => layout.gone)).toEqual([[], [2]]);
  });
});

describe("the terminal surface's measure of the stage", () => {
  let told: ReturnType<typeof windowTold>;
  let phase: WindowPhaseOnPage;
  let tell: (said: WindowPhase) => void;
  let measures: StageMeasures;
  let stage: HTMLElement;
  let frames: FrameRequestCallback[];
  let observers: WatchingObserver[];

  /** A resize observer that tells what it is told to: the elements it
   * watches, and its callback, for the case to call. */
  class WatchingObserver {
    readonly watched = new Set<Element>();
    readonly told: ResizeObserverCallback;
    constructor(told: ResizeObserverCallback) {
      this.told = told;
      observers.push(this);
    }
    observe(element: Element): void {
      this.watched.add(element);
    }
    unobserve(element: Element): void {
      this.watched.delete(element);
    }
    disconnect(): void {
      this.watched.clear();
    }
  }

  /** Run the frames asked for so far. */
  const frame = () => {
    for (const run of frames.splice(0)) run(0);
  };
  /** The page's viewport read as `width` × `height`, no resize told yet. */
  const viewport = (width: number, height: number) => {
    Object.defineProperties(window, {
      innerWidth: { configurable: true, value: width },
      innerHeight: { configurable: true, value: height },
    });
  };
  /** `element` measured at `box`. */
  const at = (element: Element, box: { x: number; y: number; width: number; height: number }) => {
    element.getBoundingClientRect = () => DOMRect.fromRect(box);
  };
  /** `element` resized, as the observers watching it are told. */
  const resized = (element: Element) => {
    for (const observer of observers) if (observer.watched.has(element)) observer.told([], observer);
  };
  /** The settled window `n`, its view `width` × `height`. */
  const settled = (n: number, width: number, height: number): WindowPhase => ({ settled: true, n, view: { width, height } });
  /** The stage measured `width` × `height`, in the view of the settled
   * window `n`. */
  const measured = (width: number, height: number, n: number | null) => ({ area: { width, height }, n });

  beforeEach(async () => {
    core.layouts.splice(0);
    core.laid.splice(0);
    document.body.innerHTML = "";
    frames = [];
    observers = [];
    vi.stubGlobal("requestAnimationFrame", (run: FrameRequestCallback) => frames.push(run));
    vi.stubGlobal("ResizeObserver", WatchingObserver);
    viewport(1280, 800);
    told = windowTold(Promise.resolve({ kind: "claimed", marker: { width: 4, height: 4, period: 8 } }));
    tell = () => {
      throw new Error("the window's phase never subscribed");
    };
    phase = createWindowPhase({
      subscribe: (onPhase) => {
        tell = onPhase;
        return Promise.resolve();
      },
    });
    phase.start(document);
    measures = createStageMeasure();
    stage = document.body.appendChild(document.createElement("div"));
    stage.className = "deck__stage";
    at(stage, { x: 0, y: 40, width: 1000, height: 700 });
    startTerminalSurface(told.terminals, { phase, measure: measures, gesture: gestureOf() }, NOBODY);
    // The claim's answer is in: the first frame measures the stage.
    await Promise.resolve();
    frame();
  });

  afterEach(() => {
    phase.dispose();
    document.documentElement.style.removeProperty(SHELL_WIDTH);
    document.documentElement.style.removeProperty(SHELL_HEIGHT);
    vi.unstubAllGlobals();
  });

  it("marks the measure with the settled window the phase's fact names as it measures, and none without the fact", () => {
    expect(measures.current(), "no phase heard: no fact").toEqual(measured(1000, 700, null));

    tell(settled(3, 1280, 800));
    frame();
    expect(measures.current()).toEqual(measured(1000, 700, 3));

    tell({ settled: false, n: 3, view: { width: 1280, height: 800 } });
    frame();
    expect(measures.current()).toEqual(measured(1000, 700, null));

    // The fact as it stands when the frame measures, not as it stood when
    // the frame was asked for.
    tell(settled(4, 1280, 800));
    tell({ settled: false, n: 4, view: { width: 1280, height: 800 } });
    frame();
    expect(measures.current()).toEqual(measured(1000, 700, null));
    tell(settled(5, 1280, 800));
    frame();
    expect(measures.current()).toEqual(measured(1000, 700, 5));
  });

  it("gives no mark for a viewport that came to the view while the phase's fact says none: it never compares them itself", () => {
    viewport(1279, 800);
    window.dispatchEvent(new Event("resize"));
    // Settled a px away from the viewport: the shell follows the viewport.
    tell(settled(6, 1280, 800));
    frame();
    expect(measures.current()).toEqual(measured(1000, 700, null));

    // The viewport reads the view now, but the phase has not laid the shell
    // anew: the stage measured in this frame stands in no settled window.
    viewport(1280, 800);
    at(stage, { x: 0, y: 40, width: 1001, height: 700 });
    resized(stage);
    frame();
    expect(measures.current()).toEqual(measured(1001, 700, null));

    // The resize told, the phase lays the shell in the view: the fact, and
    // the mark with it.
    window.dispatchEvent(new Event("resize"));
    frame();
    expect(measures.current()).toEqual(measured(1001, 700, 6));
  });

  it("asks a frame when the stage resizes — the stage the page holds now — and lays out the area it measured", () => {
    // The setup replaced the stage. Flush the mutation frames before
    // isolating the frame requested by this ResizeObserver notification.
    frame();
    core.layouts.splice(0);
    at(stage, { x: 0, y: 40, width: 900, height: 650 });
    resized(stage);
    frame();
    expect(measures.current()).toEqual(measured(900, 650, null));
    expect(core.layouts.map((layout) => layout.stage)).toEqual([{ width: 900, height: 650 }]);

    // The stage made anew: the frame that finds it watches it, and lets
    // the one gone go.
    stage.remove();
    const next = document.body.appendChild(document.createElement("div"));
    next.className = "deck__stage";
    at(next, { x: 0, y: 40, width: 800, height: 600 });
    window.dispatchEvent(new Event("resize"));
    frame();
    expect(measures.current()).toEqual(measured(800, 600, null));
    at(next, { x: 0, y: 40, width: 820, height: 600 });
    resized(stage);
    frame();
    expect(measures.current(), "the stage gone asks no frame").toEqual(measured(800, 600, null));
    resized(next);
    frame();
    expect(measures.current()).toEqual(measured(820, 600, null));
  });

  it("asks a frame each time the window's phase lays the shell anew", () => {
    tell(settled(7, 1280, 800));
    expect(frames.length, "the phase heard asks a frame").toBeGreaterThan(0);
    frame();
    expect(measures.current()).toEqual(measured(1000, 700, 7));
  });
});
