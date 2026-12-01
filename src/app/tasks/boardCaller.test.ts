import { describe, expect, it } from "vitest";
import { agentCaller, personCaller, teamRoster } from "./boardCaller";
import { pane, teamedWorkspaces, workspace } from "./testSupport";

// ws-1: team-1 = pane-1 lead, pane-2 impl-1, pane-3 impl-2; team-2 =
// pane-5 lead; root team-r = pane-7 lead. ws-2 holds pane-9 alone.

describe("who asks a board", () => {
  it("an agent asks as its seat on its team, with its team's roster", () => {
    const placed = agentCaller(teamedWorkspaces(), "pane-2");
    expect(placed && { source: placed.source, asker: placed.asker, roster: placed.roster }).toEqual({
      source: { workspace: "ws-1", team: "team-1", pane: "pane-2" },
      asker: { kind: "agent", seat: { address: "impl-1", roleId: null }, teamId: "team-1" },
      roster: ["lead", "impl-1", "impl-2"],
    });
    expect(agentCaller(teamedWorkspaces(), "pane-5")?.asker).toEqual({ kind: "agent", seat: { address: "lead", roleId: null }, teamId: "team-2" });
  });

  it("an agent on its workspace's root team asks as that team, like any other", () => {
    const placed = agentCaller(teamedWorkspaces(), "pane-7");
    expect(placed && { source: placed.source, asker: placed.asker, roster: placed.roster }).toEqual({
      source: { workspace: "ws-1", team: "team-r", pane: "pane-7" },
      asker: { kind: "agent", seat: { address: "lead", roleId: null }, teamId: "team-r" },
      roster: ["lead"],
    });
  });

  it("the head asks as the seat it holds, the role beside its address included", () => {
    // What that role may do is the catalog's to read off the seat: a head
    // of one's own sent as the bare address would be judged as the
    // built-in, and one whose role was deleted would pass for it.
    const team = { id: "team-9", name: "odd", location: { kind: "attached" as const, cwd: "/repo" } };
    const held = (roleId: string) => workspace("ws-3", "odd", [pane("pane-1", { teamId: "team-9", role: "lead", roleId })], [team]);
    expect(agentCaller([held("chief")], "pane-1")?.asker).toEqual({ kind: "agent", seat: { address: "lead", roleId: "chief" }, teamId: "team-9" });
    expect(agentCaller([held("gone")], "pane-1")?.asker).toEqual({ kind: "agent", seat: { address: "lead", roleId: "gone" }, teamId: "team-9" });
  });

  it("a pane the deck does not hold asks nothing", () => {
    expect(agentCaller(teamedWorkspaces(), "pane-42")).toBeNull();
  });

  it("the person asks as the workspace, with the roster of the team the ask is about", () => {
    const [ws] = teamedWorkspaces();
    expect(personCaller(ws, "team-2")).toEqual({ source: { workspace: "ws-1" }, asker: { kind: "user" }, roster: ["lead"] });
    expect(teamRoster(ws, "team-9")).toEqual([]);
  });
});
