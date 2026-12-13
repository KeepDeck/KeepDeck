import { describe, expect, it } from "vitest";
import { teamedWorkspace } from "../../domain/deck/reducer.testSupport";
import type { MemberLanding } from "../../domain/lifecycle";
import { deckWith, stepsOn, type ReducedDeck } from "../deckSteps.test-support";
import { landOn, personAsked, shownNewcomer, type Newcomer } from "./landing";

const PERSON: MemberLanding = { asker: "user" };
const AGENT: MemberLanding = { asker: "agent" };

/** `pane` just seated, landing as `landing` says. */
const newcomer = (pane: string, landing: MemberLanding | null): Newcomer => ({ pane, landing });

/** Land `newcomers` on ws-1 of `deck`. */
const land = (deck: ReducedDeck, ...newcomers: Newcomer[]) => landOn(stepsOn(deck), "ws-1", newcomers);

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
});

describe("shownNewcomer", () => {
  it("names the first the person asked for, in seating order — none for no newcomer, or none the person asked for", () => {
    expect(shownNewcomer([])).toBeNull();
    expect(shownNewcomer([newcomer("pane-1", AGENT), newcomer("pane-2", null)])).toBeNull();
    expect(shownNewcomer([newcomer("pane-1", null), newcomer("pane-2", PERSON), newcomer("pane-3", PERSON)])).toBe("pane-2");
  });
});

describe("personAsked", () => {
  it("is the person's ask only when the person asked — not an agent's, nor a landing or a caller with none", () => {
    expect(personAsked("user")).toBe(true);
    for (const other of ["agent", null, undefined] as const) expect(personAsked(other)).toBe(false);
  });
});
