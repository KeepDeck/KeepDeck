import { describe, expect, it } from "vitest";
import { closeHotkeyTarget } from "../../domain/deck";
import { agents, v, ws } from "../../domain/deck/hotkeys.testSupport";
import { team } from "../../domain/deck/reducer.testSupport";
import { paneHotkeyTarget } from "./hotkeyTargets";

describe("paneHotkeyTarget", () => {
  it("targets the active workspace's selected pane with its display title", () => {
    const workspaces = [
      ws("ws-1", [{ id: "pane-1" }, { id: "pane-2", agentType: "claude" }]),
    ];
    expect(
      paneHotkeyTarget(workspaces, "ws-1", v({ select: "pane-2" }), agents),
    ).toEqual({
      wsId: "ws-1",
      paneId: "pane-2",
      label: "Claude Code 2",
    });
  });

  it("prefers the pane's manual name for the confirm label", () => {
    const workspaces = [ws("ws-1", [{ id: "pane-1", name: "api" }])];
    expect(
      paneHotkeyTarget(workspaces, "ws-1", v({ select: "pane-1" }), agents),
    ).toEqual({ wsId: "ws-1", paneId: "pane-1", label: "api" });
  });

  it("falls back to a solo pane when nothing is selected", () => {
    const workspaces = [ws("ws-1", [{ id: "pane-1", agentType: "claude" }])];
    expect(paneHotkeyTarget(workspaces, "ws-1", v(), agents)).toEqual({
      wsId: "ws-1",
      paneId: "pane-1",
      label: "Claude Code 1",
    });
  });

  it("treats a stale selection as no selection", () => {
    const multi = [ws("ws-1", [{ id: "pane-1" }, { id: "pane-2" }])];
    expect(
      paneHotkeyTarget(multi, "ws-1", v({ select: "pane-9" }), agents),
    ).toBeNull();
    // …but a solo pane is still unambiguous.
    const solo = [ws("ws-1", [{ id: "pane-1" }])];
    expect(
      paneHotkeyTarget(solo, "ws-1", v({ select: "pane-9" }), agents),
    ).toMatchObject({ paneId: "pane-1" });
  });

  it("resolves the same agent ⌘W closes, so the two chords never disagree", () => {
    const workspaces = [
      ws("ws-1", [{ id: "pane-1" }, { id: "pane-2", agentType: "claude" }]),
    ];
    const viewByWs = v({ select: "pane-2" });
    const target = paneHotkeyTarget(workspaces, "ws-1", viewByWs, agents);
    expect(target).toEqual({
      wsId: "ws-1",
      paneId: "pane-2",
      label: "Claude Code 2",
    });
    expect(closeHotkeyTarget(workspaces, "ws-1", target)).toEqual({ kind: "agent", wsId: "ws-1", paneId: "pane-2", label: "Claude Code 2" });
  });

  it("has nothing to act on in an empty workspace — unlike close, which takes the workspace", () => {
    const workspaces = [ws("ws-1", [], [])];
    const target = paneHotkeyTarget(workspaces, "ws-1", {}, agents);
    expect(target).toBeNull();
    expect(closeHotkeyTarget(workspaces, "ws-1", target)).toEqual({
      kind: "workspace",
      wsId: "ws-1",
    });
  });

  it("has nothing to act on inside a team with nobody on it", () => {
    // A team with nobody on it is still a team: the workspace is not empty,
    // and inside the empty team there is no pane either.
    expect(paneHotkeyTarget([ws("ws-1", [])], "ws-1", {}, agents)).toBeNull();
    expect(paneHotkeyTarget([ws("ws-1", [])], "ws-1", v(), agents)).toBeNull();
  });

  it("has nothing to act on at the cards level, whatever the stored selection says", () => {
    // No team open: no pane is in front of the person, so a habituated
    // chord acts on nothing — not a pane a stale view names.
    const workspaces = [ws("ws-1", [{ id: "pane-1" }])];
    expect(paneHotkeyTarget(workspaces, "ws-1", {}, agents)).toBeNull();
    expect(paneHotkeyTarget(workspaces, "ws-1", { "ws-1": { select: "pane-1" } }, agents)).toBeNull();
    expect(paneHotkeyTarget(workspaces, "ws-1", v(), agents)).toMatchObject({ paneId: "pane-1" });
  });

  it("never targets another team's pane, even the selected one", () => {
    const two = [
      ws(
        "ws-1",
        [
          { id: "pane-1", team: { roleId: null, teamId: "team-1", role: "lead" } },
          { id: "pane-2", agentType: "claude", team: { roleId: null, teamId: "team-2", role: "lead" } },
          { id: "pane-3", team: { roleId: null, teamId: "team-2", role: "impl-1" } },
        ],
        [team("team-1"), team("team-2")],
      ),
    ];
    // Inside team-2 a selection on team-1's pane is stale — two candidates
    // remain, so nothing is targeted...
    expect(
      paneHotkeyTarget(two, "ws-1", { "ws-1": { teamOpen: "team-2", select: "pane-1" } }, agents),
    ).toBeNull();
    // ...and where the open team has one pane, THAT pane is the solo
    // fallback, never the foreign one the view names.
    const solo = [{ ...two[0], panes: two[0].panes.slice(0, 2) }];
    expect(
      paneHotkeyTarget(solo, "ws-1", { "ws-1": { teamOpen: "team-2", select: "pane-1" } }, agents),
    ).toMatchObject({ paneId: "pane-2", label: "Claude Code 2" });
  });

  it("ignores another workspace's selection", () => {
    const workspaces = [
      ws("ws-1", [{ id: "pane-1" }, { id: "pane-2" }]),
      ws("ws-2", [{ id: "pane-3" }]),
    ];
    expect(
      paneHotkeyTarget(
        workspaces,
        "ws-1",
        { ...v(), "ws-2": { teamOpen: "team-1", select: "pane-3" } },
        agents,
      ),
    ).toBeNull();
  });

  it("never targets a minimized pane — a blind chord must not hit an off-screen agent", () => {
    const workspaces = [
      ws("ws-1", [{ id: "pane-1" }, { id: "pane-2", agentType: "claude" }]),
    ];
    expect(
      paneHotkeyTarget(workspaces, "ws-1", v({ select: "pane-1", minimized: ["pane-1"] }), agents),
      // pane-2 is the only visible one, so it becomes the unambiguous target.
    ).toMatchObject({ paneId: "pane-2" });
  });

  it("treats the one still-visible pane as the unambiguous target", () => {
    // Numbering stays by ORIGINAL position: pane-2 is "Claude Code 2" even
    // while pane-1 is minimized.
    const workspaces = [
      ws("ws-1", [{ id: "pane-1" }, { id: "pane-2", agentType: "claude" }]),
    ];
    expect(
      paneHotkeyTarget(workspaces, "ws-1", v({ minimized: ["pane-1"] }), agents),
    ).toEqual({
      wsId: "ws-1",
      paneId: "pane-2",
      label: "Claude Code 2",
    });
  });

  it("returns null when every pane is minimized", () => {
    const workspaces = [ws("ws-1", [{ id: "pane-1" }])];
    expect(
      paneHotkeyTarget(workspaces, "ws-1", v({ select: "pane-1", minimized: ["pane-1"] }), agents),
    ).toBeNull();
  });

  it("returns null when several visible panes leave no selection", () => {
    const workspaces = [ws("ws-1", [{ id: "pane-1" }, { id: "pane-2" }])];
    expect(paneHotkeyTarget(workspaces, "ws-1", v(), agents)).toBeNull();
    expect(paneHotkeyTarget(workspaces, "nope", v(), agents)).toBeNull();
  });

  it("never targets a suspended pane placed in the tray", () => {
    const workspaces = [
      ws("ws-1", [
        {
          id: "pane-1",
          idle: {
            reason: "suspended",
            at: "2026-07-29T10:00:00.000Z",
          },
        },
        { id: "pane-2", agentType: "claude" },
        { id: "pane-3", agentType: "claude" },
      ]),
    ];
    expect(
      paneHotkeyTarget(workspaces, "ws-1", v({ select: "pane-1", suspendedTray: ["pane-1"] }), agents),
    ).toMatchObject({ paneId: "pane-2" });
    // Keeping the pane retains the existing behavior: its card is a valid
    // target (the suspend command will then explain that it is stopped).
    expect(
      paneHotkeyTarget(workspaces, "ws-1", v({ select: "pane-1" }), agents),
    ).toMatchObject({ paneId: "pane-1" });
  });
});
