import { describe, expect, it } from "vitest";
import type { Pane, Project } from "../../domain/deck";
import { team, teamedProject } from "../../domain/deck/reducer.testSupport";
import { deckWith, type ReducedDeck } from "../deckSteps.test-support";
import { askOf } from "./frameKey";
import { minimizeOn, minimizeRefusal } from "./minimize";
import { loneLoan, onLoan, onShownLoan, paneInFront, paneOnScreen, resolveSelectedPaneId, visiblePanes } from "./onStage";

const seed = (count: number): Pane[] =>
  Array.from({ length: count }, (_, index) => ({
    id: `pane-${index + 1}`,
    agentType: "claude",
    team: { roleId: null, teamId: "team-1", role: `r${index + 1}` },
  }));

/** Two teams: a-1 on team-1, a-2 and a-3 on team-2. */
const twoTeams = (): Project => ({
  ...teamedProject("a", ["a-1", "a-2", "a-3"]),
  teams: [team("team-1"), team("team-2")],
  panes: [
    { id: "a-1", agentType: "claude", team: { roleId: null, teamId: "team-1", role: "lead" } },
    { id: "a-2", agentType: "claude", team: { roleId: null, teamId: "team-2", role: "lead" } },
    { id: "a-3", agentType: "claude", team: { roleId: null, teamId: "team-2", role: "impl-1" } },
  ],
});

describe("visiblePanes", () => {
  it("drops a pane for either reason, and both", () => {
    const panes = seed(3);
    const view = { minimized: ["pane-1"], suspendedTray: ["pane-3"] };
    expect(visiblePanes(panes, view).map((pane) => pane.id)).toEqual(["pane-2"]);
  });

  it("hands the same array back when nothing is hidden, and keeps pane order otherwise", () => {
    const panes = seed(4);
    expect(visiblePanes(panes, undefined)).toBe(panes);
    expect(visiblePanes(panes, { minimized: [] })).toBe(panes);
    expect(visiblePanes(panes, { focus: ["pane-1"] })).toBe(panes);
    // Ids that match nothing hide nothing, so the same array comes back;
    // and an empty deck is its own empty answer.
    expect(visiblePanes(panes, { minimized: ["pane-99"] })).toBe(panes);
    const none: Pane[] = [];
    expect(visiblePanes(none, { minimized: ["pane-1"] })).toBe(none);
    // A hidden id that no longer matches a pane is simply ignored: the lists
    // self-heal over any pane removal without every removal path pruning them.
    expect(
      visiblePanes(panes, { minimized: ["pane-3", "pane-99"], suspendedTray: ["pane-1"] }).map(
        (pane) => pane.id,
      ),
    ).toEqual(["pane-2", "pane-4"]);
  });
});

describe("paneOnScreen", () => {
  const panes = seed(3);
  const withSuspended: Pane[] = [
    {
      ...panes[0],
      idle: {
        reason: "suspended",
        at: "2026-07-29T10:00:00.000Z",
      },
    },
    ...panes.slice(1),
  ];

  it("shows every tiled pane", () => {
    expect(paneOnScreen(panes, undefined, "pane-2")).toBe(true);
  });

  it("hides a minimized pane and keeps its siblings", () => {
    const view = { minimized: ["pane-2"] };
    expect(paneOnScreen(panes, view, "pane-2")).toBe(false);
    expect(paneOnScreen(panes, view, "pane-1")).toBe(true);
  });

  it("shows only the maximized pane", () => {
    const view = { focus: ["pane-1"] };
    expect(paneOnScreen(panes, view, "pane-1")).toBe(true);
    expect(paneOnScreen(panes, view, "pane-2")).toBe(false);
  });

  it("treats a stale maximize as no maximize", () => {
    expect(paneOnScreen(panes, { focus: ["pane-gone"] }, "pane-2")).toBe(true);
  });

  it("treats maximize on a solo pane as a no-op", () => {
    expect(paneOnScreen(seed(1), { focus: ["pane-1"] }, "pane-1")).toBe(true);
  });

  it("applies suspended tray placement", () => {
    const view = { select: "pane-1", suspendedTray: ["pane-1"] };
    expect(paneOnScreen(withSuspended, view, "pane-1")).toBe(false);
    expect(paneOnScreen(withSuspended, view, "pane-2")).toBe(true);
    expect(withSuspended[0].idle?.reason).toBe("suspended");
  });

  it("shows a suspended pane restored from the tray without waking it", () => {
    expect(paneOnScreen(withSuspended, { select: "pane-1" }, "pane-1")).toBe(true);
    expect(withSuspended[0].idle?.reason).toBe("suspended");
  });

  it("keeps a suspended pane without tray placement visible", () => {
    expect(paneOnScreen(withSuspended, undefined, "pane-1")).toBe(true);
  });

  it("never shows an unknown pane", () => {
    expect(paneOnScreen(panes, undefined, "pane-99")).toBe(false);
    expect(paneOnScreen([], undefined, "pane-1")).toBe(false);
  });
});

describe("resolveSelectedPaneId", () => {
  const panes = seed(3);

  it("keeps a live selection", () => {
    expect(resolveSelectedPaneId(panes, { select: "pane-2" })).toBe("pane-2");
  });

  it("falls back to the first live pane when the tray hid the selection", () => {
    // The suspend-to-tray transition is the one that may strand a selection
    // on a hidden pane; the grid then presents the first pane still on it.
    expect(
      resolveSelectedPaneId(panes, {
        select: "pane-2",
        minimized: ["pane-1"],
        suspendedTray: ["pane-2"],
      }),
    ).toBe("pane-3");
  });

  it("falls back to a lone live pane, and to nothing among several", () => {
    expect(
      resolveSelectedPaneId(panes, { select: "pane-9", minimized: ["pane-1", "pane-2"] }),
    ).toBe("pane-3");
    expect(resolveSelectedPaneId(panes, { select: "pane-9" })).toBeUndefined();
    // A selection minimized by hand is not repaired here: the deck's
    // transition moved it off the pane when it went (`stage/selection`), so
    // a stale one is stale.
    expect(
      resolveSelectedPaneId(panes, { select: "pane-1", minimized: ["pane-1"] }),
    ).toBeUndefined();
  });

  it("is the pane a maximize shows, whatever pane behind it the deck stored, or none", () => {
    expect(resolveSelectedPaneId(panes, { select: "pane-2", focus: ["pane-3"] })).toBe("pane-3");
    expect(resolveSelectedPaneId(panes, { focus: ["pane-3"] })).toBe("pane-3");
    // On loan to it: hidden by a reason, the one the maximize shows.
    expect(resolveSelectedPaneId(panes, { select: "pane-2", focus: ["pane-3"], minimized: ["pane-3"], suspendedTray: ["pane-1"] })).toBe("pane-3");
  });
});

describe("paneInFront", () => {
  it("is true only for a pane of the OPEN team that is on its grid", () => {
    // The notification probe's half of "on screen": a pane of a team that
    // is not open is never in front of the person, however unhidden it is
    // — an OS banner for it is the right thing, not noise.
    const project = twoTeams();
    expect(paneInFront(project, { teamOpen: "team-2" }, "a-2")).toBe(true);
    expect(paneInFront(project, { teamOpen: "team-2" }, "a-1")).toBe(false);
    expect(paneInFront(project, { teamOpen: "team-2", minimized: ["a-2"] }, "a-2")).toBe(false);
    // A spotlight on a teammate covers it.
    expect(paneInFront(project, { teamOpen: "team-2", focus: ["a-3"] }, "a-2")).toBe(false);
    // At the cards level nobody is in front.
    expect(paneInFront(project, {}, "a-2")).toBe(false);
    expect(paneInFront(project, undefined, "a-1")).toBe(false);
  });
});

const ids = (panes: readonly Pane[]) => panes.map((pane) => pane.id);

describe("a member on loan to its grid's maximize", () => {
  const all = ["pane-1", "pane-2", "pane-3"];

  it("stands on the grid whatever reason keeps it hidden", () => {
    const panes = seed(3);
    for (const hidden of [
      { minimized: ["pane-3"] },
      { suspendedTray: ["pane-3"] },
      { minimized: ["pane-3"], suspendedTray: ["pane-3"] },
    ]) {
      const view = { focus: ["pane-3"], ...hidden };
      expect(onLoan(view, "pane-3")).toBe(true);
      expect(ids(visiblePanes(panes, view))).toEqual(all);
    }
  });

  it("is no loan without its grid's spotlight, nor for a member with no reason", () => {
    const panes = seed(3);
    expect(onLoan({ minimized: ["pane-3"] }, "pane-3")).toBe(false);
    expect(onLoan({ focus: ["pane-3"] }, "pane-3")).toBe(false);
    // The spotlight on another member: the hidden one stays off the grid.
    expect(ids(visiblePanes(panes, { focus: ["pane-1"], minimized: ["pane-3"] }))).toEqual(["pane-1", "pane-2"]);
  });

  it("stands however many others are off the grid", () => {
    const view = { focus: ["pane-3"], minimized: ["pane-1", "pane-3"], suspendedTray: ["pane-2"] };
    expect(ids(visiblePanes(seed(3), view))).toEqual(["pane-3"]);
  });

  it("is the selection, on screen alone, and in front of the person", () => {
    const panes = seed(3);
    const view = { focus: ["pane-3"], minimized: ["pane-3"], select: "pane-3" };
    expect(resolveSelectedPaneId(panes, view)).toBe("pane-3");
    expect(paneOnScreen(panes, view, "pane-3")).toBe(true);
    expect(paneOnScreen(panes, view, "pane-1")).toBe(false);
    const project = twoTeams();
    const open = { teamOpen: "team-2", focus: ["a-3"], minimized: ["a-3"] };
    expect(paneInFront(project, open, "a-3")).toBe(true);
    expect(paneInFront(project, open, "a-2")).toBe(false);
  });
});

describe("the stage around a loan, as the others leave the grid", () => {
  /** team-1 open (deckWith): pane-3 on loan to the maximize, pane-1
   * minimized — pane-2 is the last other on the grid. */
  const around = () => deckWith({ select: "pane-2", focus: ["pane-3"], minimized: ["pane-1", "pane-3"] });
  const stageOf = (deck: ReducedDeck) => {
    const { projects, viewByProject } = deck.getSnapshot();
    return askOf(projects[0], viewByProject["ws-1"]);
  };
  /** The stage keeps the member on loan alone, and refuses to minimize it. */
  const keptAlone = (deck: ReducedDeck, members: readonly string[]) => {
    const ask = stageOf(deck);
    expect(ask?.members).toEqual(members);
    expect(ask?.view).toEqual({ hidden: members.filter((member) => member !== "pane-3"), maximized: null });
    expect(ask && minimizeRefusal(ask)).toEqual({ kind: "lastVisible" });
  };

  it("keeps it on the stage when the person minimizes the last other", () => {
    const deck = around();
    const asked: string[] = [];
    const unasked = () => {
      throw new Error("only a minimize is asked");
    };

    // Not refused: the member on loan stands on the grid beside it.
    expect(minimizeOn({ getSnapshot: deck.getSnapshot, minimize: (projectId, paneId) => asked.push(`${projectId}/${paneId}`), spotlight: unasked, selectPane: unasked }, "ws-1", "pane-2")).toBeNull();
    expect(asked).toEqual(["ws-1/pane-2"]);
    deck.dispatch({ type: "toggleMinimize", projectId: "ws-1", paneId: "pane-2" });

    keptAlone(deck, ["pane-1", "pane-2", "pane-3"]);
  });

  it("keeps it on the stage when an agent puts the last other to sleep in the tray", () => {
    const deck = around();
    deck.dispatch({ type: "suspendPanes", projectId: "ws-1", paneIds: ["pane-2"], at: "2026-12-14T10:00:00.000Z" });
    deck.dispatch({ type: "moveSuspendedToTray", projectId: "ws-1", paneId: "pane-2" });

    keptAlone(deck, ["pane-1", "pane-2", "pane-3"]);
  });

  it("keeps it on the stage when an agent closes the last other, while the team keeps another member", () => {
    const deck = around();
    deck.dispatch({ type: "closeAgent", projectId: "ws-1", paneId: "pane-2", at: "2026-12-14T10:00:00.000Z" });

    keptAlone(deck, ["pane-1", "pane-3"]);
  });

  it("sends it back to the shelf, the stage empty, when an agent closes the last other member of its team — as today around the last member on a grid", () => {
    // team-1 is pane-1 and pane-3 (`apart`): pane-3 on loan beside pane-1.
    // The deck drops a team of one's spotlight, and the loan with it.
    const deck = deckWith({ select: "pane-1", focus: ["pane-3"], minimized: ["pane-3"] }, true);

    deck.dispatch({ type: "closeAgent", projectId: "ws-1", paneId: "pane-1", at: "2026-12-14T10:00:00.000Z" });

    const view = deck.getSnapshot().viewByProject["ws-1"];
    expect(view?.focus).toBeUndefined();
    expect(view?.minimized).toEqual(["pane-3"]);
    expect(stageOf(deck)?.view).toEqual({ hidden: ["pane-3"], maximized: null });
  });
});

describe("onShownLoan — a loan to the maximize the stage shows", () => {
  const loan = { focus: ["pane-3"], minimized: ["pane-3"] };

  it("is the member on loan the frame shows maximized", () => {
    expect(onShownLoan(loan, "pane-3", "pane-3")).toBe(true);
  });

  it("is not a loan whose maximize the frame masks — a lone one — nor a plain maximize, nor another member", () => {
    expect(onShownLoan(loan, null, "pane-3")).toBe(false);
    expect(onShownLoan({ focus: ["pane-3"] }, "pane-3", "pane-3")).toBe(false);
    expect(onShownLoan(loan, "pane-3", "pane-1")).toBe(false);
  });
});

describe("loneLoan — a loan its grid shows no maximize for", () => {
  const project = () => deckWith().getSnapshot().projects[0];

  it("is the member on loan while it stands on its grid alone", () => {
    expect(loneLoan(project(), { focus: ["pane-3"], minimized: ["pane-1", "pane-2", "pane-3"] }, "team-1")).toBe("pane-3");
    expect(loneLoan(project(), { focus: ["pane-3"], minimized: ["pane-1", "pane-3"], suspendedTray: ["pane-2"] }, "team-1")).toBe("pane-3");
  });

  it("is none while another member stands beside the loan — its maximize shown — before it on the grid or after", () => {
    expect(loneLoan(project(), { focus: ["pane-3"], minimized: ["pane-1", "pane-3"] }, "team-1")).toBeNull();
    expect(loneLoan(project(), { focus: ["pane-1"], minimized: ["pane-1", "pane-3"] }, "team-1")).toBeNull();
  });

  it("is none for a member alone on its grid with no reason, a masked maximize of its own", () => {
    expect(loneLoan(project(), { focus: ["pane-3"], minimized: ["pane-1", "pane-2"] }, "team-1")).toBeNull();
  });

  it("is none on a grid where nobody stands, and on another team's grid", () => {
    expect(loneLoan(project(), { minimized: ["pane-1", "pane-2", "pane-3"] }, "team-1")).toBeNull();
    const apart = deckWith({}, true).getSnapshot().projects[0];
    expect(loneLoan(apart, { focus: ["pane-3"], minimized: ["pane-1", "pane-3"] }, "team-2")).toBeNull();
  });
});

describe("a member on loan waking", () => {
  /** pane-3 asleep in the tray and then on loan to the maximize. */
  const asleepOnLoan = (minimized: boolean) => {
    const deck = deckWith(minimized ? { minimized: ["pane-3"] } : {});
    deck.dispatch({ type: "suspendPanes", projectId: "ws-1", paneIds: ["pane-3"], at: "2026-12-14T10:00:00.000Z" });
    deck.dispatch({ type: "moveSuspendedToTray", projectId: "ws-1", paneId: "pane-3" });
    deck.dispatch({ type: "toggleFocus", projectId: "ws-1", paneId: "pane-3" });
    deck.dispatch({ type: "requestPanesWake", projectId: "ws-1", paneIds: ["pane-3"] });
    return deck.getSnapshot().viewByProject["ws-1"];
  };

  it("is kept when sleep was its one reason: it stays maximized, on the grid with none", () => {
    const view = asleepOnLoan(false);
    expect(onLoan(view, "pane-3")).toBe(false);
    expect(view?.focus).toEqual(["pane-3"]);
    expect(ids(visiblePanes(seed(3), view))).toEqual(["pane-1", "pane-2", "pane-3"]);
  });

  it("stays on loan when it is minimized too", () => {
    expect(onLoan(asleepOnLoan(true), "pane-3")).toBe(true);
  });
});
