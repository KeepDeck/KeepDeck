import { describe, expect, it } from "vitest";
import { type Pane, type PaneVisibilityView } from "../domain/deck";
import { visiblePanes } from "./stage/onStage";
import {
  emptyGridMessage,
  TRAY_LABELS,
  trayChipFrame,
  trayChips,
  trayChipStatus,
  trayEntryLabel,
  trayLabel,
  trayRuns,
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

  it("never shelves a member on loan to the maximize, and shelves the rest behind it", () => {
    // c minimized, yet its grid's spotlight names it: on the stage, alone.
    const loan = { focus: ["c"], minimized: ["c"] };
    expect(trayChips(panes, loan, "c", null)).toEqual([
      { paneId: "a", reason: { kind: "behind", pane: "c" } },
      { paneId: "b", reason: { kind: "behind", pane: "c" } },
    ]);
    // The last on its grid, shown alone with no maximize: still on the stage.
    expect(order(trayChips(panes, { focus: ["c"], minimized: ["a", "c"], suspendedTray: ["b"] }, null, null))).toEqual(["a", "b"]);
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

  it("partitions the team with the grid: every member is on exactly one of them", () => {
    const cases: [PaneVisibilityView | undefined, string | null][] = [
      [undefined, null],
      [{ minimized: ["a"] }, null],
      [{ suspendedTray: ["b"] }, null],
      [{ minimized: ["a"], suspendedTray: ["a", "c"] }, null],
      [undefined, "b"],
      [{ minimized: ["c"] }, "a"],
      [{ focus: ["c"], minimized: ["c"] }, "c"],
      [{ focus: ["c"], minimized: ["a", "c"], suspendedTray: ["b"] }, null],
    ];
    for (const [view, maximized] of cases) {
      const shelved = new Set(trayChips(panes, view, maximized, null).map((chip) => chip.paneId));
      const onGrid = visiblePanes(panes, view).filter(
        (p) => !shelved.has(p.id) && (maximized === null || p.id === maximized),
      );
      expect(onGrid.length + shelved.size).toBe(panes.length);
    }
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
    expect(trayEntryLabel(TRAY_LABELS.show, "Claude 2", { role: "impl-1", name: "api" })).toBe(
      "Show Claude 2, impl-1 on team api",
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
