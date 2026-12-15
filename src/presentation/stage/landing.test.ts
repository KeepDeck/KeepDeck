import { describe, expect, it } from "vitest";
import { teamedWorkspace } from "../../domain/deck/reducer.testSupport";
import type { MemberLanding } from "../../domain/lifecycle";
import { deckWith, stepsOn, type ReducedDeck } from "../deckSteps.test-support";
import { landOn, personAsked, type Newcomer } from "./landing";

const PERSON: MemberLanding = { asker: "user" };
const AGENT: MemberLanding = { asker: "agent" };

/** `pane` just seated, landing as `landing` says. */
const newcomer = (pane: string, landing: MemberLanding | null): Newcomer => ({ pane, landing });

/** Land `newcomers` on ws-1 of `deck`, which holds them already: the deck
 * before them is the deck as it stands. */
const land = (deck: ReducedDeck, ...newcomers: Newcomer[]) => landOn(stepsOn(deck), "ws-1", deck.getSnapshot(), newcomers);

/** Seat pane-4 on team-1 of `deck`, then land it as `landing` says — over
 * the deck as it stood before it was seated. */
function seatAndLand(deck: ReducedDeck, landing: MemberLanding | null): void {
  const before = deck.getSnapshot();
  deck.dispatch({ type: "addAgentPane", id: "ws-1", pane: { id: "pane-4", agentType: "claude", team: { roleId: null, teamId: "team-1", role: "impl-3" } } });
  landOn(stepsOn(deck), "ws-1", before, [newcomer("pane-4", landing)]);
}

/** team-1's grid showing pane-1 alone — pane-2 and pane-3 minimized — its
 * maximize key left on pane-1: masked, the stage shows no maximize. */
const masked = () => deckWith({ select: "pane-1", focus: ["pane-1"], minimized: ["pane-2", "pane-3"] });

/** Another workspace, ws-2, on screen in front of ws-1. */
function elsewhere(deck: ReducedDeck): ReducedDeck {
  deck.dispatch({ type: "createWorkspace", workspace: teamedWorkspace("ws-2", ["pane-9"], "team-9"), at: "2026-01-01T00:00:00.000Z" });
  return deck;
}

/** The three views a newcomer lands in: pane-3 the newcomer on team-1 in
 * front of the person; pane-2 the newcomer on team-2, not open, of a
 * workspace not on screen; pane-3 the newcomer under pane-1's maximize. */
const settings: [string, () => ReducedDeck, string][] = [
  ["on the open team", () => deckWith({ select: "pane-1" }), "pane-3"],
  ["on a team not open, of a workspace not on screen", () => elsewhere(deckWith({ select: "pane-1" }, true)), "pane-2"],
  ["under a maximize on its grid", () => deckWith({ select: "pane-1", focus: ["pane-1"] }), "pane-3"],
];

describe("landOn — what the person sees of a newcomer, by who asked for it", () => {
  it("selects the newcomer the person asked for on the open team, and changes nothing else", () => {
    const deck = deckWith({ select: "pane-1" });

    land(deck, newcomer("pane-3", PERSON));

    const after = deck.getSnapshot();
    expect(after.activeId).toBe("ws-1");
    expect(after.viewByWs["ws-1"]).toEqual({ teamOpen: "team-1", select: "pane-3" });
  });

  it("brings the workspace on screen and opens the team of a newcomer the person asked for, then selects it", () => {
    const deck = elsewhere(deckWith({ select: "pane-1" }, true));
    expect(deck.getSnapshot().activeId).toBe("ws-2");

    land(deck, newcomer("pane-2", PERSON));

    const after = deck.getSnapshot();
    expect(after.activeId).toBe("ws-1");
    expect(after.viewByWs["ws-1"]).toEqual({ teamOpen: "team-2", select: "pane-2" });
  });

  it("brings a newcomer the person asked for into the maximize up on its grid", () => {
    const deck = deckWith({ select: "pane-1", focus: ["pane-1"] });

    land(deck, newcomer("pane-3", PERSON));

    expect(deck.getSnapshot().viewByWs["ws-1"]).toEqual({ teamOpen: "team-1", select: "pane-3", focus: ["pane-3"] });
  });

  it.each(settings)("changes nothing of the deck for a newcomer an agent asked for, or one with no landing, %s", (_, setting, pane) => {
    for (const landing of [AGENT, null]) {
      const deck = setting();
      const before = deck.getSnapshot();

      land(deck, newcomer(pane, landing));

      expect(deck.getSnapshot(), String(landing?.asker)).toBe(before);
    }
  });

  it("shows the first newcomer the person asked for, and only that one", () => {
    const deck = deckWith({ select: "pane-1" });

    land(deck, newcomer("pane-2", PERSON), newcomer("pane-3", PERSON));

    expect(deck.getSnapshot().viewByWs["ws-1"]).toEqual({ teamOpen: "team-1", select: "pane-2" });
  });

  it("shows the person's newcomer seated after an agent's", () => {
    const deck = deckWith({ select: "pane-1" });

    land(deck, newcomer("pane-2", AGENT), newcomer("pane-3", PERSON));

    expect(deck.getSnapshot().viewByWs["ws-1"]).toEqual({ teamOpen: "team-1", select: "pane-3" });
  });

  it("takes off a maximize the stage did not show for a newcomer an agent asked for, or one with no landing — it stands beside the one shown — and keeps one the stage showed", () => {
    for (const landing of [AGENT, null]) {
      const deck = masked();
      seatAndLand(deck, landing);
      expect(deck.getSnapshot().viewByWs["ws-1"], String(landing?.asker)).toEqual({ teamOpen: "team-1", select: "pane-1", minimized: ["pane-2", "pane-3"] });

      const shown = deckWith({ select: "pane-1", focus: ["pane-1"] });
      seatAndLand(shown, landing);
      expect(shown.getSnapshot().viewByWs["ws-1"], String(landing?.asker)).toEqual({ teamOpen: "team-1", select: "pane-1", focus: ["pane-1"] });
    }
  });

  it("stands a newcomer the person asked for in its place, not in a maximize the stage did not show", () => {
    const deck = masked();

    seatAndLand(deck, PERSON);

    expect(deck.getSnapshot().viewByWs["ws-1"]).toEqual({ teamOpen: "team-1", select: "pane-4", minimized: ["pane-2", "pane-3"] });
  });

  it("changes nothing of the deck for no newcomer, nor for several none of which the person asked for", () => {
    for (const newcomers of [[], [newcomer("pane-2", AGENT), newcomer("pane-3", null)]]) {
      const deck = deckWith({ select: "pane-1" });
      const before = deck.getSnapshot();

      land(deck, ...newcomers);

      expect(deck.getSnapshot(), String(newcomers.length)).toBe(before);
    }
  });
});

describe("personAsked", () => {
  it("is the person's ask only when the person asked — not an agent's, nor a landing or a caller with none", () => {
    expect(personAsked("user")).toBe(true);
    for (const other of ["agent", null, undefined] as const) expect(personAsked(other)).toBe(false);
  });
});

describe("landOn beside a member on loan to the maximize, alone on its grid", () => {
  /** pane-1 minimized and on loan, the others off the grid: it stands
   * alone, its maximize masked — a plain tile to the person. */
  const lone = () => deckWith({ select: "pane-1", focus: ["pane-1"], minimized: ["pane-1", "pane-2", "pane-3"] });

  it("keeps it on the stage beside a newcomer an agent asked for, or one with no landing: its reason off, the masked key gone, the selection kept", () => {
    for (const landing of [AGENT, null]) {
      const deck = lone();

      seatAndLand(deck, landing);

      expect(deck.getSnapshot().viewByWs["ws-1"], String(landing?.asker)).toEqual({
        teamOpen: "team-1",
        select: "pane-1",
        minimized: ["pane-2", "pane-3"],
      });
    }
  });

  it("keeps it on the stage beside a newcomer the person asked for, which is shown in its place, not in a maximize", () => {
    const deck = lone();

    seatAndLand(deck, PERSON);

    expect(deck.getSnapshot().viewByWs["ws-1"]).toEqual({ teamOpen: "team-1", select: "pane-4", minimized: ["pane-2", "pane-3"] });
  });
});
