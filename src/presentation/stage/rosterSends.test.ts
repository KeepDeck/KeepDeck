import { describe, expect, it } from "vitest";
import type { Project } from "../../domain/deck";
import { deckState, team, teamedProject } from "../../domain/deck/reducer.testSupport";
import type { PageRoster } from "../../ipc/generated/arrangement/PageRoster";
import { rosterSends, rostersOf } from "./rosterSends";

/** `ws-1` with two teams: team-1 holds pane-4, pane-1 and pane-3, team-2
 * holds pane-2 — interleaved in the deck, as joins and forks leave them, in
 * no order of their ids — pane-3 sitting at `chief` on the `lead` address. */
const mixed = (): Project => {
  const project = teamedProject("ws-1", ["pane-4", "pane-2", "pane-1", "pane-3"]);
  return {
    ...project,
    teams: [team("team-1"), team("team-2")],
    panes: project.panes.map((pane) => {
      if (pane.id === "pane-2") return { ...pane, team: { teamId: "team-2", role: "lead", roleId: null } };
      if (pane.id === "pane-3") return { ...pane, team: { teamId: "team-1", role: "lead", roleId: "chief" } };
      return pane;
    }),
  };
};

/** `ws-2`, archived, its one team holding pane-9. */
const archived = (): Project => ({
  ...teamedProject("ws-2", ["pane-9"], "team-9"),
  archived: { at: "2026-12-01T00:00:00Z", phase: "archived" },
});

const seat = (address: string, roleId: string | null = null) => ({ address, roleId });

describe("rostersOf", () => {
  it("tells each team its members in the deck's order, each with the seat it holds", () => {
    expect(rostersOf(deckState({ projects: [mixed()] }))).toEqual([
      {
        team: "team-1",
        members: [
          { pane: "pane-4", seat: seat("pane-4") },
          { pane: "pane-1", seat: seat("pane-1") },
          { pane: "pane-3", seat: seat("lead", "chief") },
        ],
      },
      { team: "team-2", members: [{ pane: "pane-2", seat: seat("lead") }] },
    ]);
  });

  it("tells the teams of an archived project too: the machine keeps their shapes", () => {
    expect(rostersOf(deckState({ projects: [mixed(), archived()] })).map(({ team }) => team)).toEqual([
      "team-1",
      "team-2",
      "team-9",
    ]);
  });

  it("tells a team with no member as one with none", () => {
    const project = { ...mixed(), teams: [team("team-1"), team("team-2"), team("team-3")] };
    expect(rostersOf(deckState({ projects: [project] }))[2]).toEqual({ team: "team-3", members: [] });
  });
});

describe("rosterSends", () => {
  const sent = (): PageRoster[] => rostersOf(deckState({ projects: [mixed()] }));

  it("sends nothing when no team's members parted from those sent", () => {
    expect(rosterSends(sent(), sent())).toEqual([]);
  });

  it("sends only the team whose members parted: one joined, one left, the order moved, a seat changed", () => {
    const [one, two] = sent();
    const joined = { ...one, members: [...one.members, { pane: "pane-5", seat: seat("pane-5") }] };
    expect(rosterSends([joined, two], sent())).toEqual([joined]);
    const left = { ...one, members: one.members.slice(1) };
    expect(rosterSends([left, two], sent())).toEqual([left]);
    const moved = { ...one, members: [...one.members].reverse() };
    expect(rosterSends([moved, two], sent())).toEqual([moved]);
    const reseated = { ...two, members: [{ pane: "pane-2", seat: seat("pane-2") }] };
    expect(rosterSends([one, reseated], sent())).toEqual([reseated]);
  });

  it("sends a team not sent yet", () => {
    const fresh = { team: "team-3", members: [{ pane: "pane-7", seat: seat("lead") }] };
    expect(rosterSends([...sent(), fresh], sent())).toEqual([fresh]);
  });

  it("sends a team the deck no longer holds with no members, once", () => {
    const [one] = sent();
    expect(rosterSends([one], sent())).toEqual([{ team: "team-2", members: [] }]);
    // Told gone, it is told nothing more.
    expect(rosterSends([one], [one, { team: "team-2", members: [] }])).toEqual([]);
  });
});
