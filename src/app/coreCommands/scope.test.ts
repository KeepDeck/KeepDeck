// FIRST, before anything that reaches the mocked IPC: the doubles register
// when this module evaluates.
import { resetCoreCommandTestState, setup, workspace } from "./testSupport";
import { beforeEach, describe, expect, it } from "vitest";
import type { CommandSource } from "../../domain/commands";
import { libraryWriterOf } from "./scope";

beforeEach(() => {
  resetCoreCommandTestState();
});

/** A call from the agent in `paneId`, as the socket door mints it. */
const from = (paneId: string, workspaceId = "ws-1"): CommandSource => ({ kind: "external", client: "mcp", pane: { id: paneId, workspaceId, label: "Claude" } });

/** Two teams in one workspace, a member on each. */
const teamed = () =>
  workspace({
    teams: [
      { id: "team-1", name: "api", location: { kind: "attached", cwd: "/repo" } },
      { id: "team-2", name: "web", location: { kind: "attached", cwd: "/repo/web" } },
    ],
    panes: [
      { id: "p1", agentType: "claude", team: { teamId: "team-1", role: "lead", roleId: null } },
      { id: "p2", agentType: "claude", team: { teamId: "team-2", role: "lead", roleId: null } },
    ],
  });

describe("who a library write is from", () => {
  it("is the agent's pane with its own team and workspace, as the deck holds them", () => {
    const { deck } = setup([teamed()]);
    expect(libraryWriterOf(from("p1"), () => deck)).toEqual({ workspace: "ws-1", team: "team-1", pane: "p1" });
    expect(libraryWriterOf(from("p2"), () => deck)).toEqual({ workspace: "ws-1", team: "team-2", pane: "p2" });
  });

  it("is read by the deck, not by the call: the workspace the deck holds the pane in wins", () => {
    const { deck } = setup([teamed()]);
    expect(libraryWriterOf(from("p1", "ws-9"), () => deck)).toEqual({ workspace: "ws-1", team: "team-1", pane: "p1" });
  });

  it("is a pane the deck no longer holds by its workspace alone — which the store's gate still reads", () => {
    const { deck } = setup([teamed()]);
    expect(libraryWriterOf(from("p9"), () => deck)).toEqual({ workspace: "ws-1", team: null, pane: "p9" });
  });

  it("is nobody's for a plugin, which writes as the person", () => {
    const { deck } = setup([teamed()]);
    expect(libraryWriterOf({ kind: "plugin", pluginId: "keepdeck.voice" }, () => deck)).toBeNull();
  });
});
