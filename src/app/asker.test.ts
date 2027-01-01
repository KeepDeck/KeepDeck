import { describe, expect, it } from "vitest";
import type { CommandSource } from "../domain/commands";
import type { Workspace } from "../domain/deck";
import { createWorkspaceInstance } from "../domain/workspaceInstance";
import { commandAsker } from "./asker";

const ws: Workspace = {
  id: "ws-1",
  instance: createWorkspaceInstance(),
  name: "web",
  folders: [{ id: "root", path: "/repo" }],
  worktreeBaseDir: null,
  teams: [
    { id: "team-1", name: "api", location: { kind: "attached", cwd: "/repo" } },
    { id: "team-2", name: "web", location: { kind: "attached", cwd: "/repo/web" } },
  ],
  panes: [
    { id: "p1", agentType: "claude", team: { teamId: "team-1", role: "lead", roleId: "chief" } },
    { id: "p2", agentType: "claude", team: { teamId: "team-1", role: "impl-1", roleId: null } },
    { id: "p3", agentType: "claude", team: { teamId: "team-2", role: "lead", roleId: null } },
  ],
};

const from = (paneId: string): CommandSource => ({ kind: "external", client: "mcp", pane: { id: paneId, workspaceId: "ws-1", label: "Claude" } });

describe("who asks a judging door", () => {
  it("names an agent by its seat whole — the role beside the head's address included — and its team", () => {
    expect(commandAsker(from("p1"), [ws])).toEqual({ kind: "agent", seat: { address: "lead", roleId: "chief" }, teamId: "team-1" });
    expect(commandAsker(from("p2"), [ws])).toEqual({ kind: "agent", seat: { address: "impl-1", roleId: null }, teamId: "team-1" });
    // Each by its own team, never another's in the workspace.
    expect(commandAsker(from("p3"), [ws])).toEqual({ kind: "agent", seat: { address: "lead", roleId: null }, teamId: "team-2" });
  });

  it("is the person for a plugin, which acts for whoever installed it", () => {
    expect(commandAsker({ kind: "plugin", pluginId: "keepdeck.voice" }, [ws])).toEqual({ kind: "user" });
  });

  it("is nobody for an outside call no pane on the deck holds — never the person", () => {
    expect(commandAsker(from("p9"), [ws])).toBeNull();
    expect(commandAsker(from("p1"), [])).toBeNull();
  });
});
