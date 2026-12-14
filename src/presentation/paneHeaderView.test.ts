import { describe, expect, it } from "vitest";
import type { ActivityBadge } from "./activityBadge";
import {
  keyboardMark,
  paneControlsView,
  paneHeaderView,
  paneWindowView,
  type KeyboardMark,
  type KeyboardMarkInput,
  type PaneHeaderInput,
} from "./paneHeaderView";

const NOW = 1_700_000_000_000;
const badge = (tone: ActivityBadge["tone"], label: string, detail?: string): ActivityBadge => ({
  tone, label, sentence: label.toLowerCase(), detail, at: NOW - 3 * 60_000,
});
const input = (over: Partial<PaneHeaderInput> = {}): PaneHeaderInput => ({
  activity: null, now: NOW, ctxPct: undefined, paneLive: true, team: null, showTeamName: false, ...over,
});

describe("paneHeaderView", () => {
  it("says the state in words only while the agent needs a person or has failed", () => {
    expect(paneHeaderView(input({ activity: badge("waiting", "Needs approval") })).stateWord).toBe("Needs approval");
    expect(paneHeaderView(input({ activity: badge("failed", "Rate limited") })).stateWord).toBe("Rate limited");
    expect(paneHeaderView(input({ activity: badge("working", "Working") })).stateWord).toBeNull();
    expect(paneHeaderView(input({ activity: badge("done", "Done") })).stateWord).toBeNull();
    // An agent up at its prompt is the deck at rest: a dot, never words.
    const ready = paneHeaderView(input({ activity: badge("ready", "Ready") }));
    expect(ready.stateWord).toBeNull();
    expect(ready.status).toEqual({ tone: "ready", label: "Ready", tooltip: "Ready · 3m ago" });
    expect(paneHeaderView(input({ activity: badge("started", "Started") })).stateWord).toBeNull();
  });

  it("keeps the dot for every state, with the words and the age in its tooltip", () => {
    const view = paneHeaderView(input({ activity: badge("failed", "Rate limited", "resets 18:40") }));
    expect(view.status).toEqual({ tone: "failed", label: "Rate limited", tooltip: "Rate limited — resets 18:40 · 3m ago" });
    expect(paneHeaderView(input()).status).toBeNull();
  });

  it("says why an agent launched without KeepDeck's setup reports nothing, where its dot would be", () => {
    const view = paneHeaderView(input({ unconnected: { cause: "plan-failed", error: "boom" } }));
    expect(view.status).toEqual({
      tone: "unconnected",
      label: "Not connected to KeepDeck",
      tooltip: "Not connected to KeepDeck — KeepDeck could not set this agent up: boom. Status, mail and resume won't work until the agent restarts.",
    });
    // Never words beside the controls: the dot carries it.
    expect(view.stateWord).toBeNull();
    // The agent's own word, were one ever to come, is the fresher fact.
    expect(paneHeaderView(input({
      activity: badge("working", "Working"),
      unconnected: { cause: "plan-failed", error: "boom" },
    })).status?.tone).toBe("working");
  });

  it("names the teammate by role, adding the team only where the deck runs several", () => {
    const team = { name: "redesign", role: "impl-1" };
    expect(paneHeaderView(input({ team })).role?.text).toBe("impl-1");
    expect(paneHeaderView(input({ team, showTeamName: true })).role?.text).toBe("impl-1 · redesign");
    expect(paneHeaderView(input()).role).toBeNull();
  });

  it("shows context only while the process is live, rounded up, with its level", () => {
    expect(paneHeaderView(input({ ctxPct: 41.2 })).ctx).toEqual({ label: "42%", title: "Context 42% used", level: "ok" });
    expect(paneHeaderView(input({ ctxPct: 80 })).ctx?.level).toBe("warn");
    expect(paneHeaderView(input({ ctxPct: 80, paneLive: false })).ctx).toBeNull();
  });
});

describe("paneControlsView", () => {
  const base = { title: "api", focused: false, solo: false, canMinimize: true };

  it("offers minimize and maximize on a tiled pane, and always close", () => {
    expect(paneControlsView(base)).toEqual({
      minimize: { tip: "Minimize agent", label: "Minimize api" },
      spotlight: { tip: "Maximize", label: "Maximize api", restore: false },
      close: { label: "Close api" },
    });
  });

  it("restores instead of maximizing a maximized pane, which cannot be minimized", () => {
    const view = paneControlsView({ ...base, focused: true });
    expect(view.minimize).toBeNull();
    expect(view.spotlight).toEqual({ tip: "Restore", label: "Restore api", restore: true });
  });

  it("has no spotlight for a pane alone on the grid, and no minimize where none is wired", () => {
    expect(paneControlsView({ ...base, solo: true }).spotlight).toBeNull();
    expect(paneControlsView({ ...base, canMinimize: false }).minimize).toBeNull();
  });
});

describe("paneWindowView", () => {
  const base = { title: "api", focused: false, solo: false, minimize: null };
  const LAST = { kind: "lastVisible" } as const;

  it("offers each act in the menu, with the controls of today", () => {
    expect(paneWindowView(base)).toEqual({
      controls: {
        minimize: { tip: "Minimize agent", label: "Minimize api" },
        spotlight: { tip: "Maximize", label: "Maximize api", restore: false },
        close: { label: "Close api" },
      },
      menu: [
        { act: "maximize", label: "Maximize", refusal: null },
        { act: "minimize", label: "Minimize", refusal: null },
        { act: "close", label: "Close", refusal: null },
      ],
      menuLabel: "api actions",
    });
  });

  it("greys Minimize on the last on the grid, saying why, and drops its control", () => {
    const view = paneWindowView({ ...base, solo: true, minimize: LAST });
    expect(view.menu[1]).toEqual({ act: "minimize", label: "Minimize", refusal: "Can't minimize the last agent on the stage." });
    expect(view.controls.minimize).toBeNull();
  });

  it("greys Maximize on a pane alone on the grid, which has no spotlight control", () => {
    const view = paneWindowView({ ...base, solo: true });
    expect(view.menu[0]).toEqual({ act: "maximize", label: "Maximize", refusal: "Already fills the stage" });
    expect(view.controls.spotlight).toBeNull();
  });

  it("offers a maximized pane Restore and Minimize in its menu, with no minimize control", () => {
    const view = paneWindowView({ ...base, focused: true });
    expect(view.menu).toEqual([
      { act: "maximize", label: "Restore", refusal: null },
      { act: "minimize", label: "Minimize", refusal: null },
      { act: "close", label: "Close", refusal: null },
    ]);
    expect(view.controls.minimize).toBeNull();
    expect(view.controls.spotlight).toEqual({ tip: "Restore", label: "Restore api", restore: true });
  });

  it("gives the controls paneControlsView gives, for every input", () => {
    for (const focused of [false, true]) {
      for (const solo of [false, true]) {
        for (const canMinimize of [false, true]) {
          expect(paneControlsView({ title: "api", focused, solo, canMinimize })).toEqual(
            paneWindowView({ title: "api", focused, solo, minimize: canMinimize ? null : LAST }).controls,
          );
        }
      }
    }
  });
});

describe("keyboardMark", () => {
  /** The selected pane of two on the grid, its input holding the keyboard,
   * in the window that has it, the page's focus inside it. */
  const holding: KeyboardMarkInput = {
    input: true,
    visible: true,
    selected: true,
    keyboardFocusEnabled: true,
    windowFocused: true,
    focusInside: true,
    visibleCount: 2,
  };
  const rows: [string, Partial<KeyboardMarkInput>, KeyboardMark][] = [
    ["one on the grid", { visibleCount: 1 }, "plain"],
    ["none on the grid", { visibleCount: 0 }, "plain"],
    ["one on the grid, not selected", { visibleCount: 1, selected: false }, "plain"],
    ["not selected", { selected: false }, "dim"],
    ["not selected, the page's focus elsewhere", { selected: false, focusInside: false, windowFocused: false }, "dim"],
    ["selected, holding the keyboard in the window that has it", {}, "here"],
    ["selected, many on the grid", { visibleCount: 5 }, "here"],
    ["holding the keyboard, another app in front", { windowFocused: false }, "away"],
    ["holding the keyboard, the page's focus in a field outside", { focusInside: false }, "away"],
    ["a dialog or a covering dock has the keyboard", { keyboardFocusEnabled: false }, "away"],
    ["not on screen", { visible: false }, "away"],
    ["no input — starting or asleep — in the window that has it", { input: false, focusInside: false }, "here"],
    ["no input, the page's focus inside", { input: false }, "here"],
    ["no input, a dialog or a covering dock has the keyboard", { input: false, keyboardFocusEnabled: false }, "away"],
    ["no input, another app in front", { input: false, windowFocused: false }, "away"],
  ];

  it.each(rows)("%s", (_, over, mark) => {
    expect(keyboardMark({ ...holding, ...over })).toBe(mark);
  });
});
