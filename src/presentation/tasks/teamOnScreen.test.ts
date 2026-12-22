import { describe, expect, it } from "vitest";
import { heldAt } from "./published.test-support";
import { EVERY_TEAM, choiceKey, choiceOf, countsOf, labelsOf, oneTeam, teamOnScreen, teamsShown } from "./teamOnScreen";
import { BOARD_ORDER } from "./words";

const TEAMS = [
  { id: "team-1", name: "api" },
  { id: "team-2", name: "api" },
];

describe("teamOnScreen", () => {
  it("follows the focused task's team, then the choice, then the first", () => {
    const teams = ["team-1", "team-2"];
    expect(teamOnScreen(teams, null, null)).toEqual(oneTeam("team-1"));
    expect(teamOnScreen(teams, oneTeam("team-2"), null)).toEqual(oneTeam("team-2"));
    expect(teamOnScreen(teams, oneTeam("team-1"), "team-2")).toEqual(oneTeam("team-2"));
    expect(teamOnScreen(teams, oneTeam("team-9"), "team-9")).toEqual(oneTeam("team-1"));
    expect(teamOnScreen([], oneTeam("team-1"), null)).toBeNull();
  });

  it("keeps all of them over a task of any team, while there are several", () => {
    const teams = ["team-1", "team-2"];
    expect(teamOnScreen(teams, EVERY_TEAM, null)).toEqual(EVERY_TEAM);
    expect(teamOnScreen(teams, EVERY_TEAM, "team-2")).toEqual(EVERY_TEAM);
    expect(teamOnScreen(["team-2"], EVERY_TEAM, null)).toEqual(oneTeam("team-2"));
    expect(teamOnScreen([], EVERY_TEAM, null)).toBeNull();
  });

  it("knows a choice by its word, and none that is not there to make", () => {
    const teams = ["team-1", "team-2"];
    for (const choice of [EVERY_TEAM, oneTeam("team-2")]) expect(choiceOf(choiceKey(choice), teams)).toEqual(choice);
    expect(choiceOf("team-9", teams)).toBeNull();
    expect(choiceOf(choiceKey(EVERY_TEAM), ["team-1"])).toBeNull();
  });

  it("tells teams of one name apart by what they are", () => {
    expect(teamsShown(TEAMS, oneTeam("team-2"))).toEqual([TEAMS[1]]);
    expect(teamsShown(TEAMS, EVERY_TEAM)).toEqual(TEAMS);
    expect(teamsShown(TEAMS, null)).toEqual([]);
  });

  it("adds up what the board counts of each team, and of no other", () => {
    const { board } = heldAt(4, 27);
    const of = (id: string) => countsOf(board, [{ id }]);
    expect(of("team-1")).toEqual(board.teams["team-1"]?.counts);
    const all = countsOf(board, TEAMS);
    for (const status of BOARD_ORDER) expect(all?.[status], status).toBe(Object.values(board.tasks).filter((task) => task.head.status === status).length);
    expect(countsOf(board, [{ id: "team-9" }])).toBeUndefined();
    expect(countsOf(null, TEAMS)).toBeUndefined();
  });

  it("puts the teams' labels together, one two of them use counted once for both", () => {
    const { board } = heldAt(4, 27);
    const [facts] = Object.values(board.teams);
    const teams = { "team-1": { ...facts, labels: [{ label: "ui", count: 3 }, { label: "bell", count: 2 }] }, "team-2": { ...facts, labels: [{ label: "bell", count: 2 }, { label: "ads", count: 3 }] } };
    expect(labelsOf({ ...board, teams }, TEAMS)).toEqual([{ label: "bell", count: 4 }, { label: "ads", count: 3 }, { label: "ui", count: 3 }]);
    expect(labelsOf({ ...board, teams }, TEAMS.slice(1))).toEqual([{ label: "bell", count: 2 }, { label: "ads", count: 3 }]);
  });
});
