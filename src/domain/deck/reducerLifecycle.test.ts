import { describe, expect, it } from "vitest";
import { createWorkspaceInstance } from "../workspaceInstance";
import { deckReducer, initialDeckState, type DeckState } from "./reducer";
import { deckState as state, workspace as ws } from "./reducer.testSupport";
import type { Workspace } from "./workspaces";

describe("deckReducer restore actions ([F7])", () => {
  const idleWs: Workspace = {
    id: "ws-1",
    instance: createWorkspaceInstance(),
    name: "ws-1",
    cwd: "/tmp",
    worktreeBaseDir: null,
    teams: [{ id: "team-1", name: "team-1", location: { kind: "attached", cwd: "/tmp" } }],
    panes: [
      {
        id: "pane-1",
        agentType: "claude",
        idle: { reason: "waking", origin: "restore" },
        team: { roleId: null, teamId: "team-1", role: "lead" },
      },
      { id: "pane-2", agentType: "claude", team: { roleId: null, teamId: "team-1", role: "impl-1" } },
    ],
  };
  /** The view with the team open — a highlight only ever lives inside one. */
  const open = (view: Record<string, unknown> = {}) => ({ teamOpen: "team-1", ...view });

  it("hydrates deck-owned state while preserving the journal", () => {
    const restored = state({ workspaces: [idleWs], activeId: "ws-1" });
    const hydrated = deckReducer(initialDeckState, {
      type: "hydrate",
      state: restored,
    });
    expect(hydrated.workspaces).toBe(restored.workspaces);
    expect(hydrated.activeId).toBe(restored.activeId);
    expect(hydrated.viewByWs).toBe(restored.viewByWs);
    expect(hydrated.journal).toBe(initialDeckState.journal);
  });

  it("rejects duplicate workspace ids during hydrate", () => {
    const current = state({ workspaces: [idleWs], activeId: "ws-1" });
    const duplicate = state({
      workspaces: [idleWs, ws("ws-1", ["another-pane"])],
      activeId: "ws-1",
    });
    expect(deckReducer(current, { type: "hydrate", state: duplicate })).toBe(
      current,
    );
  });

  it("clears an idle marker", () => {
    const start = state({ workspaces: [idleWs], activeId: "ws-1" });
    const next = deckReducer(start, {
      type: "clearPaneIdle",
      wsId: "ws-1",
      paneId: "pane-1",
    });
    expect(next.workspaces[0].panes[0]).toEqual({
      id: "pane-1",
      agentType: "claude",
      team: { roleId: null, teamId: "team-1", role: "lead" },
    });
  });

  it("preserves identity when clearing a live or unknown pane", () => {
    const start = state({ workspaces: [idleWs], activeId: "ws-1" });
    expect(
      deckReducer(start, {
        type: "clearPaneIdle",
        wsId: "ws-1",
        paneId: "pane-2",
      }),
    ).toBe(start);
    expect(
      deckReducer(start, {
        type: "clearPaneIdle",
        wsId: "ws-1",
        paneId: "nope",
      }),
    ).toBe(start);
  });

  it("suspends a live pane without changing its placement by default", () => {
    const next = deckReducer(state({ workspaces: [idleWs], activeId: "ws-1" }), {
      type: "suspendPanes",
      wsId: "ws-1",
      paneIds: ["pane-2"],
      at: "2026-07-25T10:00:00.000Z",
    });
    expect(next.workspaces[0].panes[1]).toEqual({
      id: "pane-2",
      agentType: "claude",
      team: { roleId: null, teamId: "team-1", role: "impl-1" },
      idle: { reason: "suspended", at: "2026-07-25T10:00:00.000Z" },
    });
    expect(next.viewByWs).toEqual({});
  });

  /** A suspend under the Tray placement, as the orchestrator sequences it:
   * the marker, then the tray. */
  const suspendToTray = (from: DeckState) =>
    deckReducer(
      deckReducer(from, { type: "suspendPanes", wsId: "ws-1", paneIds: ["pane-2"], at: "2026-07-25T10:00:00.000Z" }),
      { type: "moveSuspendedToTray", wsId: "ws-1", paneId: "pane-2" },
    );

  it("suspends a team's cohort in ONE transition", () => {
    const start = state({ workspaces: [idleWs], activeId: "ws-1" });
    const next = deckReducer(start, {
      type: "suspendPanes",
      wsId: "ws-1",
      paneIds: ["pane-1", "pane-2"],
      at: "2026-11-19T10:00:00.000Z",
    });
    expect(next.workspaces[0].panes.map((pane) => pane.idle)).toEqual([
      { reason: "suspended", at: "2026-11-19T10:00:00.000Z" },
      { reason: "suspended", at: "2026-11-19T10:00:00.000Z" },
    ]);
    expect(deckReducer(start, { type: "suspendPanes", wsId: "ws-1", paneIds: [], at: "x" })).toBe(start);
  });

  it("wakes a team's cohort and takes exactly the woken panes off the suspended tray — minimize stays", () => {
    const AT = "2026-11-19T10:00:00.000Z";
    const down: Workspace = {
      ...idleWs,
      panes: [
        { id: "pane-1", agentType: "claude", idle: { reason: "suspended", at: AT }, team: { roleId: null, teamId: "team-1", role: "lead" } },
        { id: "pane-2", agentType: "claude", idle: { reason: "suspended", at: AT }, team: { roleId: null, teamId: "team-1", role: "impl-1" } },
        { id: "pane-3", agentType: "claude", idle: { reason: "suspended", at: AT }, team: { roleId: null, teamId: "team-1", role: "impl-2" } },
      ],
    };
    const start = state({
      workspaces: [down],
      activeId: "ws-1",
      viewByWs: { "ws-1": open({ suspendedTray: ["pane-1", "pane-2", "pane-3"], minimized: ["pane-2"] }) },
    });
    const next = deckReducer(start, { type: "requestPanesWake", wsId: "ws-1", paneIds: ["pane-1", "pane-2"] });
    expect(next.workspaces[0].panes.map((pane) => pane.idle?.reason)).toEqual(["waking", "waking", "suspended"]);
    expect(next.viewByWs).toEqual({ "ws-1": open({ suspendedTray: ["pane-3"], minimized: ["pane-2"] }) });
  });

  it("leaves a listed pane that did not wake where it is — its placement is not this ask's", () => {
    const AT = "2026-11-19T10:00:00.000Z";
    // A live pane can sit in the tray: resumed elsewhere (agent.resume) after a tray suspend.
    const mixed: Workspace = {
      ...idleWs,
      panes: [
        { id: "pane-1", agentType: "claude", idle: { reason: "suspended", at: AT }, team: { roleId: null, teamId: "team-1", role: "lead" } },
        { id: "pane-2", agentType: "claude", team: { roleId: null, teamId: "team-1", role: "impl-1" } },
      ],
    };
    const start = state({
      workspaces: [mixed],
      activeId: "ws-1",
      viewByWs: { "ws-1": open({ suspendedTray: ["pane-1", "pane-2"] }) },
    });
    const next = deckReducer(start, { type: "requestPanesWake", wsId: "ws-1", paneIds: ["pane-1", "pane-2"] });
    expect(next.viewByWs).toEqual({ "ws-1": open({ suspendedTray: ["pane-2"] }) });
  });

  it("leaves an archived workspace's cohort down AND shelved — the same state back", () => {
    const AT = "2026-11-19T10:00:00.000Z";
    const archived: Workspace = {
      ...idleWs,
      archived: { at: AT, phase: "archived" },
      panes: [{ id: "pane-1", agentType: "claude", idle: { reason: "suspended", at: AT }, team: { roleId: null, teamId: "team-1", role: "lead" } }],
    };
    const start = state({
      workspaces: [archived],
      activeId: "ws-1",
      viewByWs: { "ws-1": open({ suspendedTray: ["pane-1"] }) },
    });
    expect(deckReducer(start, { type: "requestPanesWake", wsId: "ws-1", paneIds: ["pane-1"] })).toBe(start);
  });

  it("moves a suspended pane to the tray, and leaves a pane that is not suspended where it is", () => {
    const start = state({
      workspaces: [idleWs],
      activeId: "ws-1",
      viewByWs: { "ws-1": open({ select: "pane-2" }) },
    });
    // Never suspended: no marker, so no tray entry — the same state back.
    expect(deckReducer(start, { type: "moveSuspendedToTray", wsId: "ws-1", paneId: "pane-2" })).toBe(start);
    expect(deckReducer(start, { type: "moveSuspendedToTray", wsId: "ws-1", paneId: "missing" })).toBe(start);
  });

  it("records and restores suspended Tray placement — the marker, then the tray", () => {
    const suspended = suspendToTray(
      state({
        workspaces: [idleWs],
        activeId: "ws-1",
        viewByWs: {
          "ws-1": open({ focus: ["pane-2"], select: "pane-2" }),
        },
      }),
    );
    expect(suspended.workspaces[0].panes[1].idle).toEqual({
      reason: "suspended",
      at: "2026-07-25T10:00:00.000Z",
    });
    expect(suspended.viewByWs).toEqual({
      "ws-1": open({ select: "pane-1", suspendedTray: ["pane-2"] }),
    });

    const restored = deckReducer(suspended, {
      type: "restoreSuspendedPane",
      wsId: "ws-1",
      paneId: "pane-2",
    });
    // Only the tray placement comes off: selecting the pane is the "back"
    // of presentation's, when it takes the keyboard.
    expect(restored.viewByWs).toEqual({
      "ws-1": open({ select: "pane-1" }),
    });
    expect(restored.workspaces[0].panes[1].idle).toEqual({
      reason: "suspended",
      at: "2026-07-25T10:00:00.000Z",
    });
  });

  it("keeps the minimized set distinct from suspended Tray placement", () => {
    const next = suspendToTray(
      state({
        workspaces: [idleWs],
        activeId: "ws-1",
        viewByWs: {
          "ws-1": open({ select: "pane-2", minimized: ["pane-2"] }),
        },
      }),
    );
    expect(next.viewByWs).toEqual({
      "ws-1": open({
        select: "pane-1",
        minimized: ["pane-2"],
        suspendedTray: ["pane-2"],
      }),
    });
  });

  it("repairs a selection against BOTH hidden sets when a pane joins the tray", () => {
    // A minimized pane is off the grid as surely as a suspended one, so a
    // selection stranded on it does not survive the transition; with nothing
    // left on the grid there is no pane to move it to.
    const next = suspendToTray(
      state({
        workspaces: [idleWs],
        activeId: "ws-1",
        viewByWs: {
          "ws-1": { select: "pane-1", minimized: ["pane-1"] },
        },
      }),
    );
    expect(next.viewByWs["ws-1"]).toEqual({
      minimized: ["pane-1"],
      suspendedTray: ["pane-2"],
    });
  });

  it("restores only Tray placement when the pane is also manually minimized", () => {
    const start = state({
      workspaces: [idleWs],
      activeId: "ws-1",
      viewByWs: {
        "ws-1": {
          select: "pane-1",
          minimized: ["pane-2"],
          suspendedTray: ["pane-2"],
        },
      },
    });
    const restored = deckReducer(start, {
      type: "restoreSuspendedPane",
      wsId: "ws-1",
      paneId: "pane-2",
    });
    expect(restored.viewByWs["ws-1"]).toEqual({
      select: "pane-1",
      minimized: ["pane-2"],
    });
  });

  it("does not suspend an unknown pane", () => {
    const start = state({ workspaces: [idleWs], activeId: "ws-1" });
    expect(
      deckReducer(start, {
        type: "suspendPanes",
        wsId: "ws-1",
        paneIds: ["nope"],
        at: "2026-07-25T10:00:00.000Z",
      }),
    ).toBe(start);
  });

  it("hands a suspended pane to the sweep as a manual wake", () => {
    const suspended = deckReducer(
      state({ workspaces: [idleWs], activeId: "ws-1" }),
      {
        type: "suspendPanes",
        wsId: "ws-1",
        paneIds: ["pane-2"],
        at: "2026-07-25T10:00:00.000Z",
      },
    );
    const woken = deckReducer(suspended, {
      type: "requestPanesWake",
      wsId: "ws-1",
      paneIds: ["pane-2"],
    });
    expect(woken.workspaces[0].panes[1]).toEqual({
      id: "pane-2",
      agentType: "claude",
      team: { roleId: null, teamId: "team-1", role: "impl-1" },
      idle: {
        reason: "waking",
        origin: "manual",
        from: { reason: "suspended", at: "2026-07-25T10:00:00.000Z" },
      },
    });
  });

  it("does not wake a live or unknown pane", () => {
    const start = state({ workspaces: [idleWs], activeId: "ws-1" });
    expect(
      deckReducer(start, {
        type: "requestPanesWake",
        wsId: "ws-1",
        paneIds: ["pane-2"],
      }),
    ).toBe(start);
    expect(
      deckReducer(start, {
        type: "requestPanesWake",
        wsId: "ws-1",
        paneIds: ["nope"],
      }),
    ).toBe(start);
  });

  it("wakes nobody in an archived workspace — the wake would rise on restore by itself", () => {
    const suspended = deckReducer(state({ workspaces: [idleWs], activeId: "ws-1" }), {
      type: "suspendPanes",
      wsId: "ws-1",
      paneIds: ["pane-2"],
      at: "2026-07-25T10:00:00.000Z",
    });
    const archived = deckReducer(suspended, { type: "archiveWorkspace", id: "ws-1", at: "2026-07-25T11:00:00.000Z", panes: ["pane-2"] });
    expect(deckReducer(archived, { type: "requestPanesWake", wsId: "ws-1", paneIds: ["pane-2"] })).toBe(archived);
  });

  it("returns failed manual wakes to their original idle state — a suspension by the machine's own Suspend", () => {
    const suspended = deckReducer(
      state({ workspaces: [idleWs], activeId: "ws-1" }),
      {
        type: "suspendPanes",
        wsId: "ws-1",
        paneIds: ["pane-2"],
        at: "2026-07-25T10:00:00.000Z",
      },
    );
    const waking = deckReducer(suspended, {
      type: "requestPanesWake",
      wsId: "ws-1",
      paneIds: ["pane-2"],
    });
    // A wake from a suspension is not the page's to put back…
    expect(deckReducer(waking, { type: "failPaneWake", wsId: "ws-1", paneId: "pane-2" })).toBe(waking);
    // …the machine's Suspend does, to the suspension's own date.
    const putBack = deckReducer(waking, {
      type: "suspendPanes",
      wsId: "ws-1",
      paneIds: ["pane-2"],
      at: "2026-07-25T12:00:00.000Z",
    });
    expect(putBack.workspaces[0].panes[1].idle).toEqual({
      reason: "suspended",
      at: "2026-07-25T10:00:00.000Z",
    });

    const asked = deckReducer(putBack, {
      type: "requestPanesWake",
      wsId: "ws-1",
      paneIds: ["pane-1"],
    });
    expect(
      deckReducer(asked, {
        type: "failPaneWake",
        wsId: "ws-1",
        paneId: "pane-1",
      }).workspaces[0].panes[0].idle,
    ).toEqual({ reason: "parked" });
  });

  it("leaves live, unknown, and boot wakes alone when failure is reported", () => {
    const start = state({ workspaces: [idleWs], activeId: "ws-1" });
    expect(
      deckReducer(start, {
        type: "failPaneWake",
        wsId: "ws-1",
        paneId: "pane-2",
      }),
    ).toBe(start);
    expect(
      deckReducer(start, {
        type: "failPaneWake",
        wsId: "ws-1",
        paneId: "nope",
      }),
    ).toBe(start);
    expect(
      deckReducer(start, {
        type: "failPaneWake",
        wsId: "nope",
        paneId: "pane-1",
      }),
    ).toBe(start);
    expect(
      deckReducer(start, {
        type: "failPaneWake",
        wsId: "ws-1",
        paneId: "pane-1",
      }),
    ).toBe(start);
  });

  it("resets a pane's session while preserving its idle marker and its team", () => {
    const wtWs: Workspace = {
      ...idleWs,
      cwd: "/repo",
      panes: [
        {
          id: "pane-1",
          agentType: "claude",
          idle: { reason: "waking", origin: "restore" },
          team: { roleId: null, teamId: "team-1", role: "lead" },
          session: { id: "s", boundAt: "2026-07-02T00:00:00Z" },
        },
        { id: "pane-2", agentType: "claude", team: { roleId: null, teamId: "team-1", role: "impl-1" } },
      ],
    };
    const start = state({ workspaces: [wtWs], activeId: "ws-1" });
    const reset = deckReducer(start, {
      type: "resetPaneSession",
      wsId: "ws-1",
      paneId: "pane-1",
    });
    expect(reset.workspaces[0].panes[0]).toEqual({
      id: "pane-1",
      agentType: "claude",
      idle: { reason: "waking", origin: "restore" },
      team: { roleId: null, teamId: "team-1", role: "lead" },
    });
    expect(
      deckReducer(start, {
        type: "resetPaneSession",
        wsId: "ws-1",
        paneId: "pane-2",
      }),
    ).toBe(start);
  });

  it("binds a session and lets a same-id report claim its journal row", () => {
    const session = { id: "s-1", boundAt: "2026-07-02T00:00:00Z" };
    const bound = deckReducer(
      state({ workspaces: [idleWs], activeId: "ws-1" }),
      {
        type: "setPaneSession",
        wsId: "ws-1",
        paneId: "pane-2",
        session,
        at: "2026-01-01T00:00:00.000Z",
      },
    );
    expect(bound.workspaces[0].panes[1].session).toEqual(session);
    const reReported = deckReducer(bound, {
      type: "setPaneSession",
      wsId: "ws-1",
      paneId: "pane-2",
      session: { id: "s-1", boundAt: "2026-07-02T09:00:00Z" },
      at: "2026-01-01T00:00:00.000Z",
    });
    expect(reReported.workspaces).toBe(bound.workspaces);
    expect(reReported.journal).not.toBe(bound.journal);
  });

  it("clears a session binding and preserves identity when already clear", () => {
    const session = { id: "s-1", boundAt: "2026-07-02T00:00:00Z" };
    const bound = deckReducer(
      state({ workspaces: [idleWs], activeId: "ws-1" }),
      {
        type: "setPaneSession",
        wsId: "ws-1",
        paneId: "pane-2",
        session,
        at: "2026-01-01T00:00:00.000Z",
      },
    );
    const cleared = deckReducer(bound, {
      type: "setPaneSession",
      wsId: "ws-1",
      paneId: "pane-2",
      session: null,
      at: "2026-01-01T00:00:00.000Z",
    });
    expect(cleared.workspaces[0].panes[1].session).toBeUndefined();
    expect(
      deckReducer(cleared, {
        type: "setPaneSession",
        wsId: "ws-1",
        paneId: "pane-2",
        session: null,
        at: "2026-01-01T00:00:00.000Z",
      }),
    ).toBe(cleared);
  });
});

describe("resetPaneSession", () => {
  it("drops the session so the pane can start fresh — where it runs is its team's, and stays", () => {
    const workspace: Workspace = {
      ...ws("ws-1", ["pane-1"]),
      cwd: "/repo",
      teams: [{ id: "team-1", name: "wt", location: { kind: "attached", cwd: "/repo/wt", branch: "kd/ws/1" } }],
      panes: [
        {
          id: "pane-1",
          agentType: "claude",
          idle: { reason: "waking", origin: "restore" },
          team: { roleId: null, teamId: "team-1", role: "lead" },
          session: { id: "s-1", boundAt: "2026-07-07T00:00:00Z" },
        },
      ],
    };
    const next = deckReducer(
      state({ workspaces: [workspace], activeId: "ws-1" }),
      {
        type: "resetPaneSession",
        wsId: "ws-1",
        paneId: "pane-1",
      },
    );
    expect(next.workspaces[0].panes[0]).toEqual({
      id: "pane-1",
      agentType: "claude",
      idle: { reason: "waking", origin: "restore" },
      team: { roleId: null, teamId: "team-1", role: "lead" },
    });
    expect(next.workspaces[0].teams).toBe(workspace.teams);
  });
});

describe("deckReducer team provisioning actions", () => {
  const provisioningWs: Workspace = {
    id: "ws-1",
    instance: createWorkspaceInstance(),
    name: "ws-1",
    cwd: "/repo",
    worktreeBaseDir: "/wt",
    teams: [
      {
        id: "team-1",
        name: "one",
        location: {
          kind: "provisioning",
          intent: { repo: "/repo", path: "/wt/ws-1-1", index: 1 },
        },
      },
    ],
    panes: [{ id: "pane-1", agentType: "claude", team: { roleId: null, teamId: "team-1", role: "lead" } }],
  };
  const location = (s: { workspaces: Workspace[] }) => s.workspaces[0].teams?.[0].location;

  it("resolves a team's provisioning into durable worktree facts", () => {
    const start = state({ workspaces: [provisioningWs], activeId: "ws-1" });
    const next = deckReducer(start, {
      type: "resolveTeamProvisioning",
      wsId: "ws-1",
      teamId: "team-1",
      cwd: "/wt/kd-ws-1",
      branch: "kd/ws-1/1",
    });
    expect(location(next)).toEqual({ kind: "attached", cwd: "/wt/kd-ws-1", branch: "kd/ws-1/1" });
    // The member is untouched: its directory was always its team's.
    expect(next.workspaces[0].panes[0]).toBe(provisioningWs.panes[0]);
  });

  it("ignores a late provisioning result for a team that was dissolved", () => {
    const start = state({ workspaces: [provisioningWs], activeId: "ws-1" });
    expect(
      deckReducer(start, {
        type: "resolveTeamProvisioning",
        wsId: "ws-1",
        teamId: "dissolved-long-ago",
        cwd: "/x",
        branch: "b",
      }),
    ).toBe(start);
  });

  it("records and clears a team's provisioning error", () => {
    const start = state({ workspaces: [provisioningWs], activeId: "ws-1" });
    const failed = deckReducer(start, {
      type: "setTeamProvisioningError",
      wsId: "ws-1",
      teamId: "team-1",
      error: "fatal: oops",
    });
    expect(location(failed)).toMatchObject({ kind: "provisioning", error: "fatal: oops" });
    const retrying = deckReducer(failed, {
      type: "setTeamProvisioningError",
      wsId: "ws-1",
      teamId: "team-1",
      error: null,
    });
    expect(location(retrying)).toEqual({
      kind: "provisioning",
      intent: { repo: "/repo", path: "/wt/ws-1-1", index: 1 },
    });
  });
});

describe("deckReducer setWorkspacePluginSlot", () => {
  it("sets a plugin slot and returns a new state", () => {
    const start = state({ workspaces: [ws("a", [])], activeId: "a" });
    const next = deckReducer(start, {
      type: "setWorkspacePluginSlot",
      wsId: "a",
      workspaceInstance: start.workspaces[0].instance,
      pluginId: "git",
      value: { remote: "origin" },
    });
    expect(next.workspaces[0].plugins).toEqual({ git: { remote: "origin" } });
    expect(next).not.toBe(start);
  });

  it("clears the final plugin slot and drops the bag", () => {
    const start = state({ workspaces: [ws("a", [])], activeId: "a" });
    const seeded = deckReducer(start, {
      type: "setWorkspacePluginSlot",
      wsId: "a",
      workspaceInstance: start.workspaces[0].instance,
      pluginId: "git",
      value: { remote: "origin" },
    });
    const cleared = deckReducer(seeded, {
      type: "setWorkspacePluginSlot",
      wsId: "a",
      workspaceInstance: seeded.workspaces[0].instance,
      pluginId: "git",
      value: undefined,
    });
    expect("plugins" in cleared.workspaces[0]).toBe(false);
  });

  it("preserves identity for a no-op write", () => {
    const start = state({ workspaces: [ws("a", [])], activeId: "a" });
    expect(
      deckReducer(start, {
        type: "setWorkspacePluginSlot",
        wsId: "a",
        workspaceInstance: start.workspaces[0].instance,
        pluginId: "git",
        value: undefined,
      }),
    ).toBe(start);
  });

  it("rejects a write from an old workspace lifetime", () => {
    const start = state({ workspaces: [ws("a", [])], activeId: "a" });
    expect(
      deckReducer(start, {
        type: "setWorkspacePluginSlot",
        wsId: "a",
        workspaceInstance: createWorkspaceInstance(),
        pluginId: "git",
        value: { leaked: true },
      }),
    ).toBe(start);
  });
});
