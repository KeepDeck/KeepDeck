import { describe, expect, it } from "vitest";
import { createProjectInstance } from "../../projectInstance";
import type { Project } from "../projects";
import { resetPaneSession, type Pane } from ".";

/**
 * The session reset, pinned directly. It used to drop the pane's directory
 * too; the directory is its team's now, and relocating a pane is the app
 * layer's, so all that is left to drop here is the session.
 */

const project = (panes: Pane[]): Project => ({
  id: "ws-1",
  instance: createProjectInstance(),
  name: "ws-1",
  folders: [{ id: "root", path: "/repo" }],
  worktreeBaseDir: null,
  teams: [{ id: "team-1", name: "api", location: { kind: "attached", cwd: "/repo" } }],
  panes,
});
const SEAT = { teamId: "team-1", role: "lead", roleId: null };

describe("resetPaneSession", () => {
  it("drops the session, keeping everything else — the membership included", () => {
    const pane: Pane = {
      id: "pane-1",
      agentType: "claude",
      name: "kept",
      team: { roleId: null, teamId: "team-1", role: "lead" },
      session: { id: "s-1", boundAt: "2026-07-07T00:00:00Z" },
      idle: { reason: "waking", origin: "restore" },
    };
    const next = resetPaneSession([project([pane])], "ws-1", "pane-1");
    expect(next[0].panes[0]).toEqual({
      id: "pane-1",
      agentType: "claude",
      name: "kept",
      team: { roleId: null, teamId: "team-1", role: "lead" },
      idle: { reason: "waking", origin: "restore" },
    });
  });

  it("returns the SAME array when there is no session to drop", () => {
    const bare: Pane = { id: "pane-1", agentType: "claude", team: SEAT };
    const projects = [project([bare])];
    expect(resetPaneSession(projects, "ws-1", "pane-1")).toBe(projects);
  });

  it("returns the SAME array for an unknown pane or project", () => {
    const projects = [
      project([{ id: "pane-1", agentType: "claude", team: SEAT, session: { id: "s-1", boundAt: "2026-07-07T00:00:00Z" } }]),
    ];
    expect(resetPaneSession(projects, "ws-1", "pane-9")).toBe(projects);
    expect(resetPaneSession(projects, "ws-9", "pane-1")).toBe(projects);
  });

  it("keeps a remote endpoint and drops only the session", () => {
    const pane: Pane = {
      id: "pane-1",
      agentType: "claude",
      team: SEAT,
      location: { kind: "remote", endpoint: "wss://vps" },
      session: { id: "s-1", boundAt: "2026-07-07T00:00:00Z" },
    };
    const next = resetPaneSession([project([pane])], "ws-1", "pane-1");
    expect(next[0].panes[0]).toEqual({
      id: "pane-1",
      agentType: "claude",
      team: SEAT,
      location: { kind: "remote", endpoint: "wss://vps" },
    });
  });

  it("touches only the named pane", () => {
    const other: Pane = { id: "pane-2", agentType: "claude", team: { roleId: null, teamId: "team-1", role: "impl-1" }, session: { id: "s-2", boundAt: "t" } };
    const target: Pane = { id: "pane-1", agentType: "claude", team: SEAT, session: { id: "s-1", boundAt: "t" } };
    const next = resetPaneSession([project([target, other])], "ws-1", "pane-1");
    expect(next[0].panes[1]).toBe(other);
  });
});
