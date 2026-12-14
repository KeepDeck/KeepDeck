import { describe, expect, it } from "vitest";
import {
  visiblePanes,
  type Pane,
  type PaneVisibilityView,
} from "../domain/deck";
import {
  emptyGridMessage,
  TRAY_LABELS,
  trayChipFrame,
  trayChips,
  trayChipStatus,
  trayEntryLabel,
  trayLabel,
  trayRuns,
  trayView,
  type TrayChip,
} from "./trayView";

const pane = (id: string, suspended = false): Pane => ({
  id,
  agentType: "claude",
  team: { roleId: null, teamId: "team-1", role: id },
  ...(suspended
    ? { idle: { reason: "suspended" as const, at: "2026-09-06T10:00:00.000Z" } }
    : {}),
});

const panes = [pane("a"), pane("b"), pane("c")];
const ids = (
  view: PaneVisibilityView | undefined,
  focusedHere: string | null = null,
) => trayView(panes, view, focusedHere).entries;

describe("trayView", () => {
  it("shelves a pane for each reason it is off the grid, and none when it is on it", () => {
    expect(ids(undefined)).toEqual([]);
    expect(ids({ minimized: ["b"] })).toEqual([
      { paneId: "b", reason: "minimized" },
    ]);
    expect(ids({ suspendedTray: ["c"] })).toEqual([
      { paneId: "c", reason: "suspendedTray" },
    ]);
  });

  it("shelves the panes a maximize covers, with a spotlight restore — never the focused one", () => {
    expect(ids(undefined, "a")).toEqual([
      { paneId: "b", reason: "maximized" },
      { paneId: "c", reason: "maximized" },
    ]);
    // A lone pane cannot be covered by its own spotlight.
    expect(trayView([pane("a")], undefined, "a").entries).toEqual([]);
  });

  it("shelves a pane carrying both marks for the tray restore, not the unminimize", () => {
    // Minimized by hand, then suspended from the grid: the tray restore is
    // the transition that knows how to bring it back; an unminimize would
    // leave it stopped behind the grid.
    expect(ids({ minimized: ["b"], suspendedTray: ["b"] })).toEqual([
      { paneId: "b", reason: "suspendedTray" },
    ]);
  });

  it("keeps pane order, whatever order the lists and the spotlight came in", () => {
    expect(
      ids({ minimized: ["c"], suspendedTray: ["a"] }, "b").map((e) => e.paneId),
    ).toEqual(["a", "c"]);
    expect(ids({ suspendedTray: ["c", "a"] }).map((e) => e.paneId)).toEqual([
      "a",
      "c",
    ]);
  });

  it("names the shelf by what it holds — Minimized, Suspended, or Hidden when they mix", () => {
    const stopped = [pane("a", true), pane("b", true), pane("c")];
    expect(trayView(panes, { minimized: ["a"] }, null).stateLabel).toBe(
      "Minimized",
    );
    expect(trayView(panes, undefined, "a").stateLabel).toBe("Minimized");
    expect(
      trayView(stopped, { suspendedTray: ["a", "b"] }, null).stateLabel,
    ).toBe("Suspended");
    expect(
      trayView(stopped, { minimized: ["c"], suspendedTray: ["a"] }, null)
        .stateLabel,
    ).toBe("Hidden");
    // A tray pane that is not actually stopped — woken from outside, say —
    // must not be announced as suspended.
    expect(trayView(panes, { suspendedTray: ["a"] }, null).stateLabel).toBe(
      "Hidden",
    );
  });

  it("partitions the workspace with the grid: every pane is on exactly one of them", () => {
    const cases: [PaneVisibilityView | undefined, string | null][] = [
      [undefined, null],
      [{ minimized: ["a"] }, null],
      [{ suspendedTray: ["b"] }, null],
      [{ minimized: ["a"], suspendedTray: ["a", "c"] }, null],
      [undefined, "b"],
      [{ minimized: ["c"] }, "a"],
    ];
    for (const [view, focusedHere] of cases) {
      const shelved = new Set(
        trayView(panes, view, focusedHere).entries.map((e) => e.paneId),
      );
      const onGrid = visiblePanes(panes, view).filter(
        (p) =>
          !shelved.has(p.id) && (focusedHere === null || p.id === focusedHere),
      );
      expect(onGrid.length + shelved.size).toBe(panes.length);
    }
  });
});

describe("trayChips", () => {
  const four = [pane("a"), pane("b"), pane("c"), pane("d")];
  const order = (chips: readonly TrayChip[]) => chips.map((chip) => chip.paneId);

  it("orders the chips by the team's places, not by the deck", () => {
    const view = { minimized: ["a", "c", "d"] };
    expect(order(trayChips(four, view, null, ["d", "b", "a", "c"]))).toEqual(["d", "a", "c"]);
    // Nor by the order the reasons came in.
    expect(order(trayChips(four, { minimized: ["c", "a"] }, null, ["c", "b", "a", "d"]))).toEqual(["c", "a"]);
  });

  it("puts the members the places do not hold after the rest, in the deck's order", () => {
    expect(order(trayChips(four, { minimized: ["a", "b", "c", "d"] }, null, ["c", "a"]))).toEqual(["c", "a", "b", "d"]);
  });

  it("keeps the deck's order while no shape is read", () => {
    expect(order(trayChips(four, { minimized: ["d", "a"], suspendedTray: ["c"] }, null, null))).toEqual(["a", "c", "d"]);
  });

  it("moves no chip for an agent's state", () => {
    const places = ["c", "a", "b", "d"];
    const view = { minimized: ["a", "c"], suspendedTray: ["b"] };
    const asleep = [pane("a", true), pane("b"), pane("c", true), pane("d")];
    expect(trayChips(asleep, view, null, places)).toEqual(trayChips(four, view, null, places));
    expect(order(trayChips(asleep, view, null, places))).toEqual(["c", "a", "b"]);
  });

  it("never shelves the member the stage shows alone, whatever it carries", () => {
    expect(order(trayChips(four, undefined, "b", null))).toEqual(["a", "c", "d"]);
    expect(order(trayChips(four, { minimized: ["b"] }, "b", null))).toEqual(["a", "c", "d"]);
  });

  it("shelves the members a maximize covers behind it, by name", () => {
    expect(trayChips(panes, undefined, "a", null)).toEqual([
      { paneId: "b", reason: { kind: "behind", pane: "a" } },
      { paneId: "c", reason: { kind: "behind", pane: "a" } },
    ]);
    // A reason of its own goes before the maximize it is behind.
    expect(trayChips(panes, { minimized: ["c"] }, "a", null)[1]).toEqual({ paneId: "c", reason: { kind: "minimized" } });
  });

  it("says why a member is off the grid, and none for one on it", () => {
    expect(trayChips(panes, undefined, null, null)).toEqual([]);
    expect(trayChips(panes, { minimized: ["b"], suspendedTray: ["c"] }, null, null)).toEqual([
      { paneId: "b", reason: { kind: "minimized" } },
      { paneId: "c", reason: { kind: "suspended" } },
    ]);
  });

  it("shelves a member carrying both reasons as suspended — the tray restore wakes it", () => {
    expect(trayChips(panes, { minimized: ["b"], suspendedTray: ["b"] }, null, null)).toEqual([
      { paneId: "b", reason: { kind: "suspended" } },
    ]);
  });
});

describe("trayRuns and trayLabel", () => {
  const names: Record<string, string> = { a: "lead", b: "impl-1", c: "impl-2" };
  const nameOf = (paneId: string) => names[paneId] ?? paneId;
  const chip = (paneId: string, reason: TrayChip["reason"]): TrayChip => ({ paneId, reason });

  it("says a run's reason once, on its first chip", () => {
    const runs = trayRuns(
      [chip("b", { kind: "behind", pane: "a" }), chip("c", { kind: "behind", pane: "a" }), chip("d", { kind: "minimized" })],
      nameOf,
    );
    expect(runs).toEqual([
      { label: "Behind lead:", starts: true },
      { label: "Behind lead:", starts: false },
      { label: "Minimized:", starts: true },
    ]);
    expect(runs.map((_, i) => trayLabel(runs, i, 0))).toEqual(["Behind lead:", null, "Minimized:"]);
  });

  it("follows the places where the reasons alternate: each run says its own", () => {
    const runs = trayRuns(
      [
        chip("b", { kind: "behind", pane: "a" }),
        chip("c", { kind: "suspended" }),
        chip("d", { kind: "behind", pane: "a" }),
        chip("e", { kind: "suspended" }),
      ],
      nameOf,
    );
    expect(runs.map((_, i) => trayLabel(runs, i, 0))).toEqual(["Behind lead:", "Suspended:", "Behind lead:", "Suspended:"]);
  });

  it("tells behind one member from behind another", () => {
    const runs = trayRuns([chip("c", { kind: "behind", pane: "a" }), chip("d", { kind: "behind", pane: "b" })], nameOf);
    expect(runs).toEqual([
      { label: "Behind lead:", starts: true },
      { label: "Behind impl-1:", starts: true },
    ]);
  });

  it("repeats the reason on the first chip drawn, when the drawing begins inside a run", () => {
    const runs = trayRuns(
      [chip("a", { kind: "minimized" }), chip("b", { kind: "minimized" }), chip("c", { kind: "minimized" }), chip("d", { kind: "suspended" })],
      nameOf,
    );
    // The row draws a and b; the overflow begins at c.
    expect([2, 3].map((i) => trayLabel(runs, i, 2))).toEqual(["Minimized:", "Suspended:"]);
    expect(trayLabel(runs, 1, 0)).toBeNull();
  });
});

describe("TRAY_LABELS", () => {
  it("counts the overflow's agents with the noun that agrees", () => {
    expect(TRAY_LABELS.more(1)).toBe("1 more agent");
    expect(TRAY_LABELS.more(3)).toBe("3 more agents");
  });
});

describe("trayEntryLabel", () => {
  it("names the act, the agent and where it stands on its team", () => {
    expect(trayEntryLabel("Restore", "Claude 2", { role: "impl-1", name: "api" })).toBe(
      "Restore Claude 2, impl-1 on team api",
    );
  });
});

describe("emptyGridMessage", () => {
  const stopped = [pane("a", true), pane("b", true)];

  it("says what every agent on the team is, in the words the stage used", () => {
    expect(emptyGridMessage(panes, { minimized: ["a", "b", "c"] }).title).toBe(
      "Every agent on this team is minimized",
    );
    expect(emptyGridMessage(stopped, { suspendedTray: ["a", "b"] }).title).toBe(
      "Every agent on this team is suspended",
    );
    // Every agent in the tray, but not every one of them stopped.
    expect(
      emptyGridMessage([pane("a", true), pane("b")], {
        suspendedTray: ["a", "b"],
      }).title,
    ).toBe("Every agent on this team is in the tray");
    expect(
      emptyGridMessage(panes, { minimized: ["a", "b"], suspendedTray: ["c"] })
        .title,
    ).toBe("Every agent on this team is hidden");
    // Some in the tray, the rest minimized by a double mark: nothing is
    // merely minimized, so the tray is what there is to say.
    expect(
      emptyGridMessage(panes, {
        minimized: ["a"],
        suspendedTray: ["a", "b", "c"],
      }).title,
    ).toBe("Every agent on this team is in the tray");
  });

  it("tells an empty team apart from a team that is all off the grid", () => {
    // "Every agent is suspended" over nobody would be vacuously true and
    // entirely wrong: nobody is on the team, and that is what it says.
    expect(emptyGridMessage([], undefined)).toEqual({
      title: "No agents on this team",
      sub: "Add one with “+ Member”, or disband the team from its card",
    });
  });

  it("promises 'they keep running' only while nothing is in the tray", () => {
    expect(emptyGridMessage(panes, { minimized: ["a", "b", "c"] }).sub).toBe(
      "They keep running — restore one below to bring it back",
    );
    expect(emptyGridMessage(stopped, { suspendedTray: ["a", "b"] }).sub).toBe(
      "Restore one below to inspect it",
    );
    expect(
      emptyGridMessage(panes, { minimized: ["a", "b"], suspendedTray: ["c"] })
        .sub,
    ).toBe("Restore one below to inspect it");
  });
});

describe("trayChipStatus", () => {
  it("speaks only for the agents that need a person or have failed", () => {
    expect(trayChipStatus({ state: "waiting" })).toEqual({
      tone: "waiting",
      word: "needs you",
    });
    expect(trayChipStatus({ state: "failed" })).toEqual({
      tone: "failed",
      word: "failed",
    });
    expect(trayChipStatus({ state: "working" })).toEqual({
      tone: "working",
      word: null,
    });
    expect(trayChipStatus({ state: "done" })).toEqual({
      tone: "done",
      word: null,
    });
  });

  it("says nothing for an agent with no activity", () => {
    expect(trayChipStatus(undefined)).toBeNull();
  });
});

describe("trayChipFrame", () => {
  it("wears the pane's frame, as an unselected pane in the grid wears it", () => {
    expect(trayChipFrame({ state: "waiting" }, false)).toBe("waiting");
    expect(trayChipFrame({ state: "working" }, true)).toBe("working");
    expect(trayChipFrame({ state: "done" }, false)).toBe("done");
  });

  it("rings a stopped agent with no activity, and leaves an unreported running one bare", () => {
    expect(trayChipFrame(undefined, true)).toBe("stopped");
    expect(trayChipFrame(undefined, false)).toBe("none");
  });

  it("leaves an agent up at its prompt bare, with no word — a minimized pane at rest is no news", () => {
    for (const state of ["started", "ready"] as const) {
      expect(trayChipFrame({ state }, false), state).toBe("none");
      expect(trayChipStatus({ state }), state).toEqual({ tone: state, word: null });
    }
  });
});
