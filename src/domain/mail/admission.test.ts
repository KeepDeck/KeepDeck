import { describe, expect, it } from "vitest";
import type { Pane, Project } from "../deck";
import { createProjectInstance } from "../projectInstance";
import { seatsOnDeck, seatsOnTeam } from "./admission";

const on = (id: string, teamId: string, role: string): Pane => ({ id, agentType: "claude", team: { roleId: null, teamId, role } });

const makeProject = (panes: Pane[]): Project => ({
  id: "ws-1",
  instance: createProjectInstance(),
  name: "ws",
  folders: [{ id: "root", path: "/repo" }],
  worktreeBaseDir: null,
  panes,
  teams: [
    { id: "team-1", name: "api", location: { kind: "attached", cwd: "/repo" } },
    { id: "team-2", name: "web", location: { kind: "attached", cwd: "/repo/web" } },
  ],
});

// Who may join a team is the role catalog's, in Rust; what the page hands
// it is the team's seats, as the deck holds them.
describe("seatsOnTeam", () => {
  const seat = (address: string) => ({ address, roleId: null });

  it("is the seats the team's members hold, in deck order, and no other team's", () => {
    const project = makeProject([on("p1", "team-1", "lead"), on("p2", "team-2", "lead"), on("p3", "team-1", "impl-1")]);
    expect(seatsOnTeam(project, "team-1")).toEqual([seat("lead"), seat("impl-1")]);
  });

  it("leaves out the pane moving onto the team, which holds no seat there yet", () => {
    const project = makeProject([on("p1", "team-1", "lead"), on("p3", "team-1", "impl-1")]);
    expect(seatsOnTeam(project, "team-1", "p1")).toEqual([seat("impl-1")]);
  });
});

// A role is the catalog's, not a team's: what an agent may not make again
// is any role a pane holds anywhere on the deck.
describe("seatsOnDeck", () => {
  it("is every pane's seat, on every team of every project — an archived one's too, which a restore brings back", () => {
    const working = makeProject([on("p1", "team-1", "lead"), on("p2", "team-2", "impl-1")]);
    const deep: Pane = { id: "p3", agentType: "claude", team: { roleId: "deep-reviewer", teamId: "team-1", role: "reviewer-2" } };
    const archived: Project = { ...makeProject([deep]), id: "ws-2", archived: { at: "2026-11-30T00:00:00Z", phase: "archived" } };
    expect(seatsOnDeck([working, archived])).toEqual([
      { address: "lead", roleId: null },
      { address: "impl-1", roleId: null },
      { address: "reviewer-2", roleId: "deep-reviewer" },
    ]);
  });
});
