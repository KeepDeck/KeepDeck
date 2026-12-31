// @vitest-environment happy-dom
import { act, createElement, createRef } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import { AppRuntimeProvider } from "../../app/runtimeContext";
import type { HoleCalls, TerminalSurface } from "../../app/terminalSurface";
import { createFileOpenManager, TerminalSurfaceProvider } from "../../app/testing";
import type { SessionId } from "../../ipc/generated/lifecycle/SessionId";
import type { Findings } from "../../ipc/generated/terminal/Findings";
import type { HoleForm } from "../../ipc/generated/terminal/HoleForm";
import type { Search } from "../../ipc/generated/terminal/Search";
import { NOTICE_MS } from "../../presentation/terminal/holeStatus";
import { TerminalHole, type HoleKeyboard } from "./TerminalHole";

/** A surface that keeps what the holes did with it, in order, what each
 * was handed to call on, what each searched, and what each was told of its
 * input and its form. */
function recordingSurface() {
  const said: string[] = [];
  const holes: HTMLElement[] = [];
  const calls: HoleCalls[] = [];
  const searched: Search[] = [];
  const inputs: string[] = [];
  const forms: (HoleForm | null)[] = [];
  const surface: TerminalSurface = {
    hole(element: HTMLElement, session: SessionId, handed: HoleCalls) {
      holes.push(element);
      calls.push(handed);
      said.push(`hole ${String(session)}`);
      return {
        search: (search) => searched.push(search),
        input: (on) => inputs.push(`${String(session)} ${String(on)}`),
        form: (form) => forms.push(form),
        release: () => said.push(`let go ${String(session)}`),
      };
    },
  };
  return { surface, said, holes, calls, searched, inputs, forms };
}

// The app's openers: a URL's browser, and the file-open chain, whose one
// in-app opener passes on every file, so the system's takes it.
const openUrl = vi.fn(async (_url: string) => {});
/** The app's word on what a text names of its own: task-1 opens. */
const openReference = vi.fn((key: string) => (key === "task-1" ? null : `${key} is nowhere`));
const systemOpen = vi.fn(async (_path: string) => {});
const declines = { pluginId: "viewer", entry: { id: "preview", label: "Preview", open: async () => false } };
const fileOpen = createFileOpenManager(() => [declines], systemOpen, () => {});

/** The hole as drawn, over a surface that records — what is measured and
 * shown through it is the surface's to decide; this pins only what the hole
 * draws and that it hands its element to the surface while it is mounted. */
describe("TerminalHole", () => {
  let host: HTMLElement;
  let root: Root;
  let keyboard: HoleKeyboard;
  let givenBack: number;

  beforeEach(() => {
    host = document.createElement("div");
    document.body.appendChild(host);
    root = createRoot(host);
    givenBack = 0;
    keyboard = { input: createRef<HTMLTextAreaElement>(), field: createRef<HTMLInputElement>(), giveBack: () => (givenBack += 1) };
  });

  afterEach(() => {
    act(() => root.unmount());
    document.body.innerHTML = "";
  });

  const render = (surface: TerminalSurface, session: SessionId, cwd: string | null = null, input = true, form: HoleForm | null = null) =>
    act(() =>
      root.render(
        createElement(
          AppRuntimeProvider,
          { runtime: { fileOpen, openReference, shell: { openUrl, listApplications: async () => [] } } },
          createElement(TerminalSurfaceProvider, { surface }, createElement(TerminalHole, { session, input, form, keyboard, cwd })),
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

  it("tells its hole whether the person's input reaches the program, from the start and as it changes, in the same hole", () => {
    const { surface, said, inputs } = recordingSurface();
    render(surface, 7, null, false);
    expect(inputs[0]).toBe("7 false");
    render(surface, 7, null, true);
    render(surface, 7, null, false);
    // The hole of another terminal is told too, from its start.
    render(surface, 8, null, false);
    expect(inputs.filter((told, at) => told !== inputs[at - 1])).toEqual(["7 false", "7 true", "7 false", "8 false"]);
    expect(said).toEqual(["hole 7", "let go 7", "hole 8"]);
  });

  it("tells its hole the form its terminal is counted by, from the start and as it changes, in the same hole", () => {
    const { surface, said, forms } = recordingSurface();
    const tile: HoleForm = { widthOf: 0.5, widthPx: -11, heightOf: 1, heightPx: -36 };
    render(surface, 7, null, true, tile);
    expect(forms[0]).toBe(tile);
    // Its box, then the tile's form again: the same hole is told each.
    render(surface, 7, null, true, null);
    render(surface, 7, null, true, tile);
    expect(forms.filter((told, at) => told !== forms[at - 1])).toEqual([tile, null, tile]);
    expect(said).toEqual(["hole 7"]);
  });

  it("opens its terminal's links — a path relative to its cwd — and shows over itself what comes of a click", async () => {
    const { surface, said, calls } = recordingSurface();
    render(surface, 7, "/wt");
    const [handed] = calls;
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

  it("keeps a newer reference hint when the earlier path rejects", async () => {
    const { surface, calls } = recordingSurface();
    render(surface, 7, "/wt");
    let fail!: (reason: Error) => void;
    systemOpen.mockImplementationOnce(() => new Promise<void>((_, reject) => { fail = reject; }));
    const at = { x: 1, y: 2 };
    await act(async () => calls[0].open({ kind: "path", target: "~/old" }, at));
    act(() => calls[0].open({ kind: "reference", target: "task-99" }, at));
    await act(async () => fail(new Error("gone")));
    expect(host.querySelector(".terminal-hole > .pane-hint")?.textContent).toBe("task-99 is nowhere");
  });

  it("clears the earlier link's error once a later click opens its own", async () => {
    const { surface, calls } = recordingSurface();
    render(surface, 7, "/wt");
    systemOpen.mockImplementationOnce(() => Promise.reject(new Error("gone")));
    const at = { x: 1, y: 2 };
    const hint = () => host.querySelector(".terminal-hole > .pane-hint")?.textContent;
    await act(async () => calls[0].open({ kind: "path", target: "old" }, at));
    expect(hint()).toBe("Couldn't open /wt/old");
    await act(async () => calls[0].open({ kind: "url", target: "https://a.b/c" }, at));
    expect(hint()).toBeUndefined();
  });

  const LOST = "Oldest history dropped to free space";
  const REFUSED = "Couldn't copy — text too large";
  const UNREACHED = "Couldn't load that part of history";
  /** All the hole says of its terminal, a line each. */
  const lines = () => [...host.querySelectorAll(".terminal-hole__status")].map((line) => line.textContent);
  const words = () => lines()[0] ?? null;
  const pass = (ms: number) => act(() => void vi.advanceTimersByTime(ms));

  /** The hole of terminal 7, and what the surface calls on in the hole
   * shown last. */
  function shown() {
    const { surface, calls } = recordingSurface();
    render(surface, 7);
    const last = () => present(calls[calls.length - 1], "a hole");
    return {
      surface,
      late: (late: boolean) => act(() => last().late(late)),
      unreadable: (unreadable: boolean) => act(() => last().unreadable(unreadable)),
      unreached: () => act(() => last().unreached()),
      lost: (lost: boolean) => act(() => last().lost(lost)),
      copied: (refused: "tooLarge" | null) => act(() => last().copied(refused)),
    };
  }

  describe("a history that lost lines behind a copy refused", () => {
    beforeEach(() => void vi.useFakeTimers());
    afterEach(() => void vi.useRealTimers());

    it("is said for its whole while once the refusals told with it and after it are over", () => {
      const { lost, copied } = shown();
      act(() => {
        lost(true);
        copied("tooLarge");
      });
      pass(NOTICE_MS - 1);
      copied("tooLarge");
      pass(NOTICE_MS - 1);
      expect(words()).toBe(REFUSED);
      pass(1);
      expect(words()).toBe(LOST);
      pass(NOTICE_MS - 1);
      expect(words()).toBe(LOST);
      pass(1);
      expect(words()).toBe(null);
      expect(vi.getTimerCount()).toBe(0);
    });

    it("goes on for what was left of its while when a refusal cuts in, and at once when a copy then succeeds", () => {
      const { lost, copied } = shown();
      lost(true);
      pass(NOTICE_MS - 1000);
      copied("tooLarge");
      expect(words()).toBe(REFUSED);
      pass(500);
      copied(null);
      expect(words()).toBe(LOST);
      pass(999);
      expect(words()).toBe(LOST);
      pass(1);
      expect(words()).toBe(null);
    });

    it("is never said once the history is wiped, and a loss after that is said for a whole while", () => {
      const { lost, copied } = shown();
      lost(true);
      pass(NOTICE_MS - 1);
      copied("tooLarge");
      lost(false);
      pass(NOTICE_MS);
      expect(words()).toBe(null);
      lost(true);
      // Wiped and lost again while it is said, the end of its while coming
      // before the hole is drawn anew.
      pass(NOTICE_MS - 1);
      act(() => {
        lost(false);
        lost(true);
        vi.advanceTimersByTime(1);
      });
      pass(NOTICE_MS - 1);
      expect(words()).toBe(LOST);
      pass(1);
      expect(words()).toBe(null);
    });

    // The surface tells a loss that still stands to each new hole; here it
    // tells nothing, so whatever is said would be left from before.
    it("leaves nothing of its while to another terminal, nor to its own shown again, when the surface tells no loss anew", () => {
      const { surface, lost, copied } = shown();
      lost(true);
      copied("tooLarge");
      render(surface, 8);
      expect(words()).toBe(null);
      render(surface, 7);
      expect(words()).toBe(REFUSED);
      pass(NOTICE_MS);
      expect(words()).toBe(null);
    });
  });

  describe("a place its view was not taken to", () => {
    beforeEach(() => void vi.useFakeTimers());
    afterEach(() => void vi.useRealTimers());

    it("is said for its while in one line, and for a whole while more when told again", () => {
      const { unreached } = shown();
      unreached();
      expect(lines()).toEqual([UNREACHED]);
      pass(NOTICE_MS - 1);
      unreached();
      expect(lines()).toEqual([UNREACHED]);
      pass(NOTICE_MS - 1);
      expect(lines()).toEqual([UNREACHED]);
      pass(1);
      expect(lines()).toEqual([]);
      expect(vi.getTimerCount()).toBe(0);
    });

    it("is said through the frames its view shows meanwhile, and a frame that cannot be read after it", () => {
      const { late, unreadable, unreached } = shown();
      late(true);
      unreached();
      // The view shows the frame it went back to.
      late(false);
      unreadable(false);
      expect(lines()).toEqual([UNREACHED]);
      unreadable(true);
      expect(lines()).toEqual([UNREACHED]);
      pass(NOTICE_MS);
      expect(lines()).toEqual(["Couldn't load history"]);
    });

    it("gives way to a copy refused, and is said for what is left of its while once a copy then succeeds", () => {
      const { unreached, copied } = shown();
      copied("tooLarge");
      unreached();
      expect(lines()).toEqual([REFUSED]);
      pass(1000);
      copied(null);
      expect(lines()).toEqual([UNREACHED]);
      pass(NOTICE_MS - 1001);
      expect(lines()).toEqual([UNREACHED]);
      pass(1);
      expect(lines()).toEqual([]);
    });

    it("is said before a history that lost lines, which has what was left of its while after it", () => {
      const { lost, unreached } = shown();
      lost(true);
      pass(1000);
      unreached();
      pass(NOTICE_MS - 1);
      unreached();
      pass(NOTICE_MS - 1);
      expect(lines()).toEqual([UNREACHED]);
      pass(1);
      expect(lines()).toEqual([LOST]);
      pass(NOTICE_MS - 1001);
      expect(lines()).toEqual([LOST]);
      pass(1);
      expect(lines()).toEqual([]);
    });

    it("is never said of another terminal shown in its place", () => {
      const { surface, unreached } = shown();
      unreached();
      render(surface, 8);
      expect(lines()).toEqual([]);
      unreached();
      expect(lines()).toEqual([UNREACHED]);
      render(surface, 7);
      expect(lines()).toEqual([]);
    });
  });

  it("hands what the app names to the app, never to a file's opener, and says at the click why it did not open", () => {
    const { surface, calls } = recordingSurface();
    render(surface, 7, "/wt");
    systemOpen.mockClear();
    act(() => calls[0]?.open({ kind: "reference", target: "task-1" }, { x: 1, y: 2 }));
    expect(openReference).toHaveBeenLastCalledWith("task-1");
    expect(host.querySelector(".pane-hint")).toBeNull();
    act(() => calls[0]?.open({ kind: "reference", target: "task-99" }, { x: 1, y: 2 }));
    expect(host.querySelector(".pane-hint")?.textContent).toBe("task-99 is nowhere");
    expect(systemOpen).not.toHaveBeenCalled();
  });

  describe("its find bar", () => {
    const bar = () => host.querySelector(".find-bar");
    const field = () => present(host.querySelector<HTMLInputElement>(".find-bar__input"), "the find field");
    const counter = () => host.querySelector(".find-bar__counter")?.textContent ?? null;
    /** Type `text` into the field as a person does: its value, then input. */
    const type = (text: string) =>
      act(() => {
        const input = field();
        Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set?.call(input, text);
        input.dispatchEvent(new Event("input", { bubbles: true }));
      });
    const press = (init: KeyboardEventInit) => {
      const event = new KeyboardEvent("keydown", { bubbles: true, cancelable: true, ...init });
      act(() => void field().dispatchEvent(event));
      return event;
    };
    const told = (calls: HoleCalls[], findings: Findings) => act(() => calls[0]?.found(findings));

    it("opens beside the hole, out of it, on the hole's Cmd+F, focused, and searches the selection the view offers", () => {
      const { surface, calls, searched } = recordingSurface();
      render(surface, 7);
      expect(bar()).toBeNull();
      act(() => calls[0]?.find());
      expect(bar()?.parentElement).toBe(host);
      expect(bar()?.previousElementSibling?.className).toBe("terminal-hole");
      expect(document.activeElement).toBe(field());
      expect(searched).toEqual([{ kind: "find", query: "", options: { matchCase: false, regex: false, wholeWord: false }, offered: true, asked: 1 }]);
      // The view searched the selection: the field shows it, selected.
      told(calls, { kind: "counted", asked: 1, query: "файл", count: 2, current: 1, scanning: false, incomplete: false });
      expect([field().value, field().selectionStart, field().selectionEnd]).toEqual(["файл", 0, 4]);
      expect(counter()).toBe("1/2");
    });

    it("searches as the person types and toggles, steps on Enter and Shift+Enter, cancelled, and leaves other keys to the field", () => {
      const { surface, calls, searched } = recordingSurface();
      render(surface, 7);
      act(() => calls[0]?.find());
      type("ab");
      act(() => present(host.querySelector<HTMLButtonElement>('.find-bar__toggle[title="Whole word"]'), "whole word").click());
      expect(searched.slice(1)).toEqual([
        { kind: "find", query: "ab", options: { matchCase: false, regex: false, wholeWord: false }, offered: false, asked: 2 },
        { kind: "find", query: "ab", options: { matchCase: false, regex: false, wholeWord: true }, offered: false, asked: 3 },
      ]);
      expect(host.querySelector('.find-bar__toggle[title="Whole word"]')?.getAttribute("aria-pressed")).toBe("true");
      told(calls, { kind: "counted", asked: 3, query: "ab", count: 5, current: 1, scanning: false, incomplete: false });
      const older = press({ key: "Enter", code: "Enter", keyCode: 13 });
      // The view moved to the older hit: the counter follows it.
      told(calls, { kind: "counted", asked: 3, query: "ab", count: 5, current: 2, scanning: false, incomplete: false });
      expect(counter()).toBe("2/5");
      const newer = press({ key: "Enter", code: "Enter", keyCode: 13, shiftKey: true });
      const alt = press({ key: "Enter", code: "Enter", keyCode: 13, altKey: true });
      const letter = press({ key: "c", code: "KeyC", keyCode: 67 });
      expect(searched.slice(3)).toEqual([{ kind: "older" }, { kind: "newer" }, { kind: "newer" }]);
      expect([older.defaultPrevented, newer.defaultPrevented, alt.defaultPrevented, letter.defaultPrevented]).toEqual([true, true, true, false]);
    });

    it("on a button, closes on Escape and gives the pane its keyboard back, and leaves Enter to press the button", () => {
      const { surface, calls, searched } = recordingSurface();
      render(surface, 7);
      act(() => calls[0]?.find());
      type("ab");
      const toggle = present(host.querySelector<HTMLButtonElement>(".find-bar__toggle"), "a toggle");
      act(() => toggle.focus());
      const enter = new KeyboardEvent("keydown", { key: "Enter", code: "Enter", keyCode: 13, bubbles: true, cancelable: true });
      act(() => void toggle.dispatchEvent(enter));
      expect([enter.defaultPrevented, searched.length]).toEqual([false, 2]);
      const escape = new KeyboardEvent("keydown", { key: "Escape", code: "Escape", keyCode: 27, bubbles: true, cancelable: true });
      act(() => void toggle.dispatchEvent(escape));
      expect([bar(), escape.defaultPrevented, givenBack]).toEqual([null, true, 1]);
      expect(searched[searched.length - 1]).toEqual({ kind: "end" });
    });

    it("keeps the keyboard where it is on a press on its buttons, and leaves a press in the field to the field", () => {
      const { surface, calls } = recordingSurface();
      render(surface, 7);
      act(() => calls[0]?.find());
      const press = (target: Element) => {
        const event = new MouseEvent("mousedown", { bubbles: true, cancelable: true });
        act(() => void target.dispatchEvent(event));
        return event.defaultPrevented;
      };
      expect(press(present(host.querySelector(".find-bar__toggle"), "a toggle"))).toBe(true);
      expect(press(present(host.querySelector(".find-bar .ui-close"), "the close"))).toBe(true);
      expect(press(field())).toBe(false);
    });

    it("closes on Escape, ending the search and giving the pane its keyboard back, and keeps its query for the next opening", () => {
      const { surface, calls, searched } = recordingSurface();
      render(surface, 7);
      act(() => calls[0]?.find());
      type("x");
      const escape = press({ key: "Escape", code: "Escape", keyCode: 27 });
      expect([bar(), escape.defaultPrevented, givenBack]).toEqual([null, true, 1]);
      expect(searched[searched.length - 1]).toEqual({ kind: "end" });
      act(() => calls[0]?.find());
      expect(field().value).toBe("x");
      expect(searched[searched.length - 1]).toMatchObject({ kind: "find", query: "x", offered: true });
    });

    it("closes when its view ends the search, giving the keyboard back unless it is held elsewhere", () => {
      const { surface, calls } = recordingSurface();
      render(surface, 7);
      act(() => calls[0]?.find());
      told(calls, { kind: "counted", asked: 1, query: "", count: 0, current: null, scanning: false, incomplete: false });
      told(calls, { kind: "ended", asked: 1 });
      expect([bar(), givenBack]).toEqual([null, 1]);
      act(() => calls[0]?.find());
      told(calls, { kind: "counted", asked: 2, query: "", count: 0, current: null, scanning: false, incomplete: false });
      const elsewhere = document.body.appendChild(document.createElement("input"));
      act(() => elsewhere.focus());
      told(calls, { kind: "ended", asked: 2 });
      expect([bar(), givenBack, document.activeElement]).toEqual([null, 1, elsewhere]);
      elsewhere.remove();
    });
  });
});
