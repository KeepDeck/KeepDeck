import { describe, expect, it } from "vitest";
import type { ActivityBadge } from "./activityBadge";
import {
  headerPressAct,
  keyboardMark,
  opensHeaderMenu,
  paneHeaderView,
  paneTitleClass,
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
  activity: null, reach: { kind: "running" }, now: NOW, ctxPct: undefined, paneLive: true, team: null, showTeamName: false, ...over,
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
    expect(paneHeaderView(input()).status).toEqual({ tone: "started", label: "Idle", tooltip: "Idle" });
  });

  it("says that an agent is on its way up, or does not run and why, whatever it said last", () => {
    expect(paneHeaderView(input({ reach: { kind: "starting" } })).status).toEqual({ tone: "starting", label: "Starting", tooltip: "Starting" });
    const restarting = paneHeaderView(input({ reach: { kind: "starting" }, activity: badge("failed", "Old error") }));
    expect(restarting.status.label).toBe("Starting");
    expect(restarting.stateWord).toBeNull();
    const unknown = paneHeaderView(input({ reach: { kind: "down", why: "unconfirmed" }, activity: badge("failed", "Old error") }));
    expect(unknown.status.label).toBe("Unknown");
    expect(unknown.stateWord).toBeNull();
    const down = paneHeaderView(input({ reach: { kind: "down", why: "exited" }, activity: badge("waiting", "Needs approval") }));
    expect(down.status).toEqual({ tone: "stopped", label: "Stopped", tooltip: "Stopped — this agent has exited" });
    expect(down.stateWord).toBeNull();
  });

  it("says why an agent launched without KeepDeck's setup reports nothing, where its dot would be", () => {
    const view = paneHeaderView(input({ unconnected: { cause: "plan-failed", error: "boom" } }));
    expect(view.status).toEqual({
      tone: "unconnected",
      label: "Not connected to KeepDeck",
      tooltip: "Not connected to KeepDeck — KeepDeck could not set this agent up: boom. KeepDeck's tools, status, mail and resume won't work until the agent restarts.",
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

describe("paneWindowView", () => {
  const base = { title: "api", focused: false, solo: false, minimize: null, keep: false, task: null, renaming: false };
  const LAST = { kind: "lastVisible" } as const;

  it("offers each act in the menu, with the controls of today", () => {
    expect(paneWindowView(base)).toEqual({
      controls: {
        minimize: { tip: "Minimize agent", label: "Minimize api" },
        keep: null,
        spotlight: { tip: "Maximize", label: "Maximize api", restore: false },
        close: { label: "Close api" },
      },
      menuOpens: true,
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

  it("opens the task its agent is on from the menu's first line", () => {
    const view = paneWindowView({ ...base, task: "task-7" });
    expect(view.menu[0]).toEqual({ act: "openTask", label: "Open task-7", refusal: null });
    expect(view.menu.slice(1)).toEqual(paneWindowView(base).menu);
  });

  it("opens no menu while its title is being renamed — the rename's field holds the bar — and the same controls and lines", () => {
    const renaming = paneWindowView({ ...base, renaming: true });
    expect(renaming.menuOpens).toBe(false);
    expect({ ...renaming, menuOpens: true }).toEqual(paneWindowView(base));
  });

  it("keeps the minimize control to a pane that may be minimized and is not maximized, the spotlight to one not alone, close to all", () => {
    for (const focused of [false, true]) {
      for (const solo of [false, true]) {
        for (const minimize of [null, LAST]) {
          const { controls } = paneWindowView({ ...base, focused, solo, minimize });
          expect(controls.minimize !== null, `focused ${focused}, solo ${solo}, ${minimize?.kind ?? "may"}`).toBe(
            minimize === null && !focused,
          );
          expect(controls.spotlight === null).toBe(solo);
          expect(controls.close).toEqual({ label: "Close api" });
        }
      }
    }
  });
});

describe("paneWindowView of a pane on loan to the maximize", () => {
  it("offers Keep on the stage as a control, beside Restore, and adds no line to the menu", () => {
    const loan = { title: "api", focused: true, solo: false, minimize: null, keep: true, task: null, renaming: false };
    const view = paneWindowView(loan);
    expect(view.controls.keep).toEqual({ tip: "Keep api on the stage once the maximize ends", label: "Keep on the stage" });
    expect(view.controls.spotlight).toEqual({ tip: "Restore", label: "Restore api", restore: true });
    expect(view.menu).toEqual(paneWindowView({ ...loan, keep: false }).menu);
  });

  it("offers it to no pane on no loan", () => {
    expect(paneWindowView({ title: "api", focused: true, solo: false, minimize: null, keep: false, task: null, renaming: false }).controls.keep).toBeNull();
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
    alone: false,
  };
  const rows: [string, Partial<KeyboardMarkInput>, KeyboardMark][] = [
    ["alone on the grid", { alone: true }, "plain"],
    ["alone on the grid, not selected", { alone: true, selected: false }, "plain"],
    ["not selected", { selected: false }, "dim"],
    ["not selected, the page's focus elsewhere", { selected: false, focusInside: false, windowFocused: false }, "dim"],
    ["selected, holding the keyboard in the window that has it", {}, "here"],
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

describe("opensHeaderMenu", () => {
  it.each([
    ["the right button", 2, false, true],
    ["the left button with Control, as macOS opens a context menu", 0, true, true],
    ["the right button with Control", 2, true, true],
    ["the left button", 0, false, false],
    ["the middle button", 1, false, false],
    ["the middle button with Control", 1, true, false],
  ])("%s", (_, button, ctrlKey, opens) => {
    expect(opensHeaderMenu({ button, ctrlKey })).toBe(opens);
  });
});

describe("headerPressAct", () => {
  const nowhere = { onControl: false, inRename: false };
  const onControl = { onControl: true, inRename: false };
  const inRename = { onControl: false, inRename: true };
  it.each([
    ["the left button on the header's bare part or its name grabs the tile", 0, false, nowhere, "grab"],
    ["the middle button there is the tile's too — the drag manager takes the left alone", 1, false, nowhere, "grab"],
    ["the left button on a control is the control's", 0, false, onControl, "control"],
    ["the middle button on a control is the control's", 1, false, onControl, "control"],
    ["the left button in the name's field types there", 0, false, inRename, "rename"],
    ["the right button opens the menu", 2, false, nowhere, "menu"],
    ["the left button with Control opens the menu", 0, true, nowhere, "menu"],
    ["the right button on a control opens the menu, not the control", 2, false, onControl, "menu"],
    ["the left button with Control on a control opens the menu", 0, true, onControl, "menu"],
    ["the right button in the name's field opens the menu, as it does today", 2, false, inRename, "menu"],
  ] as const)("%s", (_, button, ctrlKey, at, act) => {
    expect(headerPressAct({ button, ctrlKey, ...at })).toBe(act);
  });
});

describe("paneTitleClass", () => {
  it.each<[KeyboardMark, string]>([
    ["plain", "pane__title"],
    ["dim", "pane__title pane__title--dim"],
    ["here", "pane__title pane__title--here"],
    ["away", "pane__title pane__title--away"],
  ])("%s: %s", (mark, classes) => {
    expect(paneTitleClass(mark)).toBe(classes);
  });
});
