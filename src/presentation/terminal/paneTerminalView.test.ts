import { describe, expect, it } from "vitest";
import { holdsKeyboard, keyboardTakenBy, launchingView, shownSession, type PaneKeyboardState } from "./paneTerminalView";

describe("shownSession — which terminal a pane shows", () => {
  it("is the session its program runs in, or ran in while its terminal is kept", () => {
    expect(shownSession({ kind: "live", session: 4 })).toBe(4);
    expect(shownSession({ kind: "exited", session: 4 })).toBe(4);
    expect(shownSession({ kind: "exited", session: null })).toBeNull();
  });

  it("is none before the spawn answers, nor when it failed", () => {
    for (const kind of ["none", "starting", "failed"] as const) expect(shownSession({ kind }), kind).toBeNull();
  });
});

describe("holdsKeyboard — when a pane's hole holds the keyboard", () => {
  const held: PaneKeyboardState = { input: true, visible: true, selected: true, keyboardFocusEnabled: true };

  it("holds it while the pane is the selected one on screen, its hole has an input and nothing covers it", () => {
    expect(holdsKeyboard(held)).toBe(true);
  });

  it("lets it go when any of them is not so", () => {
    for (const field of ["input", "visible", "selected", "keyboardFocusEnabled"] as const) {
      expect(holdsKeyboard({ ...held, [field]: false }), field).toBe(false);
    }
  });
});

describe("keyboardTakenBy — where a pane that takes the keyboard puts it", () => {
  it("puts it in the hole's input, unless the find bar's field holds it already", () => {
    expect(keyboardTakenBy(false)).toBe("input");
    expect(keyboardTakenBy(true)).toBe("field");
  });
});

describe("launchingView — what the launch overlay says", () => {
  it("says it is starting, and once the wait is slow, so, offering a fork", () => {
    expect(launchingView(false)).toEqual({ status: "Starting session", label: "Starting…", slow: null });
    expect(launchingView(true).slow).toEqual({ notice: "Taking longer than usual", fork: "Fork" });
  });
});
