import { describe, expect, it } from "vitest";
import { agentCaller, personCaller, teamRoster } from "./boardCaller";
import { pane, teamedWorkspaces, workspace } from "./testSupport";

// ws-1: team-1 = pane-1 lead, pane-2 impl-1, pane-3 impl-2; team-2 =
// pane-5 lead; root team-r = pane-7 lead. ws-2 holds pane-9 alone.

describe("who asks a board", () => {
  it("an agent asks as its pane, its role's standing and its team, with its team's roster", () => {
    const placed = agentCaller(teamedWorkspaces(), "pane-2");
    expect(placed && { source: placed.source, actor: placed.actor, roster: placed.roster }).toEqual({
      source: { workspace: "ws-1", team: "team-1", pane: "pane-2" },
      actor: { kind: "agent", pane: "pane-2", role: "impl-1", standing: "reports", teamId: "team-1" },
      roster: ["lead", "impl-1", "impl-2"],
    });
    expect(agentCaller(teamedWorkspaces(), "pane-5")?.actor).toMatchObject({ role: "lead", standing: "leads", teamId: "team-2" });
  });

  it("an agent on its workspace's root team asks as that team, like any other", () => {
    const placed = agentCaller(teamedWorkspaces(), "pane-7");
    expect(placed && { source: placed.source, actor: placed.actor, roster: placed.roster }).toEqual({
      source: { workspace: "ws-1", team: "team-r", pane: "pane-7" },
      actor: { kind: "agent", pane: "pane-7", role: "lead", standing: "leads", teamId: "team-r" },
      roster: ["lead"],
    });
  });

  it("a role the catalog cannot place stands nowhere", () => {
    const team = { id: "team-9", name: "odd", location: { kind: "attached" as const, cwd: "/repo" } };
    const odd = workspace("ws-3", "odd", [pane("pane-1", { teamId: "team-9", role: "bard-1" })], [team]);
    expect(agentCaller([odd], "pane-1")?.actor).toEqual({ kind: "agent", pane: "pane-1", role: "bard-1", standing: null, teamId: "team-9" });
  });

  it("the head stands as the role its seat holds — none when the catalog lost it", () => {
    // At `lead` whichever role holds the place: read off the seat, a head
    // whose role was deleted does not pass for the built-in.
    const team = { id: "team-9", name: "odd", location: { kind: "attached" as const, cwd: "/repo" } };
    const lost = workspace("ws-3", "odd", [{ ...pane("pane-1", { teamId: "team-9", role: "lead" }), team: { teamId: "team-9", role: "lead", roleId: "gone" } }], [team]);
    expect(agentCaller([lost], "pane-1")?.actor).toMatchObject({ role: "lead", standing: null });
  });

  it("a pane the deck does not hold asks nothing", () => {
    expect(agentCaller(teamedWorkspaces(), "pane-42")).toBeNull();
  });

  it("the person asks as the workspace, with the roster of the team the ask is about", () => {
    const [ws] = teamedWorkspaces();
    expect(personCaller(ws, "team-2")).toEqual({ source: { workspace: "ws-1" }, actor: { kind: "user" }, roster: ["lead"] });
    expect(teamRoster(ws, "team-9")).toEqual([]);
  });
});
