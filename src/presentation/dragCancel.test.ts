import { describe, expect, it } from "vitest";
import { deckReducer, type DeckAction, type DeckState, type Pane } from "../domain/deck";
import { deckState, team, project } from "../domain/deck/reducer.testSupport";
import { deckCancelsDrag } from "./dragCancel";

const AT = "2026-01-01T00:00:00Z";

const member = (id: string, teamId: string): Pane => ({
  id,
  agentType: "claude",
  team: { teamId, role: id, roleId: null },
});

/** `ws-1` in front with its root team open — `p1` and `p2` on the stage —
 * beside `team-b` (`b1`) and the empty `team-c`; `ws-2` behind it. */
const deck: DeckState = (() => {
  const root = project("ws-1", ["p1", "p2"]);
  return deckState({
    projects: [
      {
        ...root,
        teams: [...(root.teams ?? []), team("team-b"), team("team-c")],
        panes: [...root.panes, member("b1", "team-b")],
      },
      project("ws-2", ["q1"]),
    ],
    activeId: "ws-1",
    viewByProject: { "ws-1": { teamOpen: "team-ws-1" } },
  });
})();

/** The deck after `action`, through the real reducer — which must have
 * changed it, or the case asks about nothing. */
const after = (action: DeckAction, from: DeckState = deck): DeckState => {
  const next = deckReducer(from, action);
  expect(next).not.toBe(from);
  return next;
};

describe("deckCancelsDrag — which change of the deck ends a pointer drag", () => {
  it("keeps a drag over the deck as it was", () => {
    expect(deckCancelsDrag(deck, deck, ["p1"])).toBe(false);
  });

  it.each<[string, DeckAction]>([
    ["the strip's own drag reorders the projects", { type: "moveProject", id: "ws-2", place: { before: "ws-1" } }],
    ["an agent joins the open team", { type: "addAgentPane", id: "ws-1", pane: member("p3", "team-ws-1") }],
    ["an agent whose tile it does not hold leaves", { type: "closeAgent", projectId: "ws-1", paneId: "p2", at: AT }],
    ["another pane is highlighted", { type: "selectPane", projectId: "ws-1", paneId: "p2" }],
    ["another tile is minimized", { type: "toggleMinimize", projectId: "ws-1", paneId: "p2" }],
    ["the dock opens", { type: "toggleDock", projectId: "ws-1" }],
    ["the dock shows another tab", { type: "setDockTab", projectId: "ws-1", tabId: "files" }],
  ])("keeps a drag holding p1 when %s", (_change, action) => {
    expect(deckCancelsDrag(deck, after(action), ["p1"])).toBe(false);
  });

  it("ends a drag when another project comes to the front, both stages at their team cards", () => {
    const cards = after({ type: "closeTeam", projectId: "ws-1" });
    expect(deckCancelsDrag(cards, after({ type: "selectProject", id: "ws-2" }, cards), [])).toBe(true);
  });

  it.each<[string, DeckAction]>([
    ["another team opens", { type: "openTeam", projectId: "ws-1", teamId: "team-b" }],
    ["the stage goes back to the team cards", { type: "closeTeam", projectId: "ws-1" }],
  ])("ends a drag when %s", (_change, action) => {
    expect(deckCancelsDrag(deck, after(action), [])).toBe(true);
  });

  it("ends a drag when the open team is disbanded", () => {
    const onEmpty = after({ type: "openTeam", projectId: "ws-1", teamId: "team-c" });
    const gone = after({ type: "dissolveTeam", projectId: "ws-1", teamId: "team-c" }, onEmpty);
    expect(deckCancelsDrag(onEmpty, gone, [])).toBe(true);
  });

  it("ends a drag whose tile leaves the stage", () => {
    const closed = after({ type: "closeAgent", projectId: "ws-1", paneId: "p1", at: AT });
    expect(deckCancelsDrag(deck, closed, ["p1"])).toBe(true);
    expect(deckCancelsDrag(deck, closed, ["p2"])).toBe(false);
  });

  it("ends a drag whose tile is minimized off the grid", () => {
    const minimized = after({ type: "toggleMinimize", projectId: "ws-1", paneId: "p1" });
    expect(deckCancelsDrag(deck, minimized, ["p1"])).toBe(true);
  });

  it("ends a drag whose tile a suspend puts in the tray, not before", () => {
    const asleep = after({ type: "suspendPanes", projectId: "ws-1", paneIds: ["p1"], at: AT });
    expect(deckCancelsDrag(deck, asleep, ["p1"])).toBe(false);
    const shelved = after({ type: "moveSuspendedToTray", projectId: "ws-1", paneId: "p1" }, asleep);
    expect(deckCancelsDrag(asleep, shelved, ["p1"])).toBe(true);
  });
});
