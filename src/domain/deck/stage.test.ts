import { describe, expect, it } from "vitest";
import { openTeamOf, stagePanes } from "./stage";
import { team, teamedProject } from "./reducer.testSupport";
import type { Project } from "./projects";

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

describe("stagePanes", () => {
  it("lays out nothing at the cards level, and one team's members inside it", () => {
    const project = twoTeams();
    expect(stagePanes(project, undefined)).toEqual([]);
    expect(stagePanes(project, {})).toEqual([]);
    expect(stagePanes(project, { teamOpen: "team-2" }).map((pane) => pane.id)).toEqual(["a-2", "a-3"]);
    expect(stagePanes(project, { teamOpen: "team-1" }).map((pane) => pane.id)).toEqual(["a-1"]);
  });

  it("reads a team the project no longer has as the cards level", () => {
    // A persisted id can outlive its team; an open nothing would lay out
    // nothing AND offer no way back, so it is the cards level instead.
    const project = twoTeams();
    expect(openTeamOf(project, { teamOpen: "team-404" })).toBeUndefined();
    expect(stagePanes(project, { teamOpen: "team-404" })).toEqual([]);
  });
});
