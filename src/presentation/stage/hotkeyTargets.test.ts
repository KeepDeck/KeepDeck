import { describe, expect, it } from "vitest";
import { closeHotkeyTarget } from "../../domain/deck";
import { agents, v, project } from "../../domain/deck/hotkeys.testSupport";
import { team } from "../../domain/deck/reducer.testSupport";
import { maximizeHotkeyTarget, paneHotkeyTarget } from "./hotkeyTargets";

describe("paneHotkeyTarget", () => {
  it("targets the active project's selected pane with its display title", () => {
    const projects = [
      project("ws-1", [{ id: "pane-1" }, { id: "pane-2", agentType: "claude" }]),
    ];
    expect(
      paneHotkeyTarget(projects, "ws-1", v({ select: "pane-2" }), agents),
    ).toEqual({
      projectId: "ws-1",
      paneId: "pane-2",
      label: "Claude Code 2",
    });
  });

  it("prefers the pane's manual name for the confirm label", () => {
    const projects = [project("ws-1", [{ id: "pane-1", name: "api" }])];
    expect(
      paneHotkeyTarget(projects, "ws-1", v({ select: "pane-1" }), agents),
    ).toEqual({ projectId: "ws-1", paneId: "pane-1", label: "api" });
  });

  it("falls back to a solo pane when nothing is selected", () => {
    const projects = [project("ws-1", [{ id: "pane-1", agentType: "claude" }])];
    expect(paneHotkeyTarget(projects, "ws-1", v(), agents)).toEqual({
      projectId: "ws-1",
      paneId: "pane-1",
      label: "Claude Code 1",
    });
  });

  it("treats a stale selection as no selection", () => {
    const multi = [project("ws-1", [{ id: "pane-1" }, { id: "pane-2" }])];
    expect(
      paneHotkeyTarget(multi, "ws-1", v({ select: "pane-9" }), agents),
    ).toBeNull();
    // …but a solo pane is still unambiguous.
    const solo = [project("ws-1", [{ id: "pane-1" }])];
    expect(
      paneHotkeyTarget(solo, "ws-1", v({ select: "pane-9" }), agents),
    ).toMatchObject({ paneId: "pane-1" });
  });

  it("resolves the same agent ⌘W closes, so the two chords never disagree", () => {
    const projects = [
      project("ws-1", [{ id: "pane-1" }, { id: "pane-2", agentType: "claude" }]),
    ];
    const viewByProject = v({ select: "pane-2" });
    const target = paneHotkeyTarget(projects, "ws-1", viewByProject, agents);
    expect(target).toEqual({
      projectId: "ws-1",
      paneId: "pane-2",
      label: "Claude Code 2",
    });
    expect(closeHotkeyTarget(projects, "ws-1", target)).toEqual({ kind: "agent", projectId: "ws-1", paneId: "pane-2", label: "Claude Code 2" });
  });

  it("has nothing to act on in an empty project — unlike close, which takes the project", () => {
    const projects = [project("ws-1", [], [])];
    const target = paneHotkeyTarget(projects, "ws-1", {}, agents);
    expect(target).toBeNull();
    expect(closeHotkeyTarget(projects, "ws-1", target)).toEqual({
      kind: "project",
      projectId: "ws-1",
    });
  });

  it("has nothing to act on inside a team with nobody on it", () => {
    // A team with nobody on it is still a team: the project is not empty,
    // and inside the empty team there is no pane either.
    expect(paneHotkeyTarget([project("ws-1", [])], "ws-1", {}, agents)).toBeNull();
    expect(paneHotkeyTarget([project("ws-1", [])], "ws-1", v(), agents)).toBeNull();
  });

  it("has nothing to act on at the cards level, whatever the stored selection says", () => {
    // No team open: no pane is in front of the person, so a habituated
    // chord acts on nothing — not a pane a stale view names.
    const projects = [project("ws-1", [{ id: "pane-1" }])];
    expect(paneHotkeyTarget(projects, "ws-1", {}, agents)).toBeNull();
    expect(paneHotkeyTarget(projects, "ws-1", { "ws-1": { select: "pane-1" } }, agents)).toBeNull();
    expect(paneHotkeyTarget(projects, "ws-1", v(), agents)).toMatchObject({ paneId: "pane-1" });
  });

  it("never targets another team's pane, even the selected one", () => {
    const two = [
      project(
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

  it("ignores another project's selection", () => {
    const projects = [
      project("ws-1", [{ id: "pane-1" }, { id: "pane-2" }]),
      project("ws-2", [{ id: "pane-3" }]),
    ];
    expect(
      paneHotkeyTarget(
        projects,
        "ws-1",
        { ...v(), "ws-2": { teamOpen: "team-1", select: "pane-3" } },
        agents,
      ),
    ).toBeNull();
  });

  it("never targets a minimized pane — a blind chord must not hit an off-screen agent", () => {
    const projects = [
      project("ws-1", [{ id: "pane-1" }, { id: "pane-2", agentType: "claude" }]),
    ];
    expect(
      paneHotkeyTarget(projects, "ws-1", v({ select: "pane-1", minimized: ["pane-1"] }), agents),
      // pane-2 is the only visible one, so it becomes the unambiguous target.
    ).toMatchObject({ paneId: "pane-2" });
  });

  it("treats the one still-visible pane as the unambiguous target", () => {
    // Numbering stays by ORIGINAL position: pane-2 is "Claude Code 2" even
    // while pane-1 is minimized.
    const projects = [
      project("ws-1", [{ id: "pane-1" }, { id: "pane-2", agentType: "claude" }]),
    ];
    expect(
      paneHotkeyTarget(projects, "ws-1", v({ minimized: ["pane-1"] }), agents),
    ).toEqual({
      projectId: "ws-1",
      paneId: "pane-2",
      label: "Claude Code 2",
    });
  });

  it("returns null when every pane is minimized", () => {
    const projects = [project("ws-1", [{ id: "pane-1" }])];
    expect(
      paneHotkeyTarget(projects, "ws-1", v({ select: "pane-1", minimized: ["pane-1"] }), agents),
    ).toBeNull();
  });

  it("returns null when several visible panes leave no selection", () => {
    const projects = [project("ws-1", [{ id: "pane-1" }, { id: "pane-2" }])];
    expect(paneHotkeyTarget(projects, "ws-1", v(), agents)).toBeNull();
    expect(paneHotkeyTarget(projects, "nope", v(), agents)).toBeNull();
  });

  it("never targets a suspended pane placed in the tray", () => {
    const projects = [
      project("ws-1", [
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
      paneHotkeyTarget(projects, "ws-1", v({ select: "pane-1", suspendedTray: ["pane-1"] }), agents),
    ).toMatchObject({ paneId: "pane-2" });
    // Keeping the pane retains the existing behavior: its card is a valid
    // target (the suspend command will then explain that it is stopped).
    expect(
      paneHotkeyTarget(projects, "ws-1", v({ select: "pane-1" }), agents),
    ).toMatchObject({ paneId: "pane-1" });
  });
});

describe("maximizeHotkeyTarget", () => {
  const multi = [project("ws-1", [{ id: "pane-1" }, { id: "pane-2" }])];

  it("maximizes the selected pane", () => {
    expect(
      maximizeHotkeyTarget(multi, "ws-1", v({ select: "pane-2" })),
    ).toEqual({ projectId: "ws-1", paneId: "pane-2" });
  });

  it("restores the maximized pane even when the selection points elsewhere", () => {
    expect(
      maximizeHotkeyTarget(multi, "ws-1", v({ focus: ["pane-1"], select: "pane-2" })),
    ).toEqual({ projectId: "ws-1", paneId: "pane-1" });
  });

  it("falls back to the selection when the focus entry is stale", () => {
    expect(
      maximizeHotkeyTarget(multi, "ws-1", v({ focus: ["pane-9"], select: "pane-2" })),
    ).toEqual({ projectId: "ws-1", paneId: "pane-2" });
  });

  it("returns null for a solo pane — it is already full-size", () => {
    const solo = [project("ws-1", [{ id: "pane-1" }])];
    expect(
      maximizeHotkeyTarget(solo, "ws-1", v({ select: "pane-1" })),
    ).toBeNull();
  });

  it("returns null when the selection is stale or absent", () => {
    expect(maximizeHotkeyTarget(multi, "ws-1", v())).toBeNull();
    expect(
      maximizeHotkeyTarget(multi, "ws-1", v({ select: "pane-9" })),
    ).toBeNull();
  });

  it("returns null for an unknown active project, an empty one, or the cards level", () => {
    expect(maximizeHotkeyTarget([], "ws-1", {})).toBeNull();
    expect(maximizeHotkeyTarget([project("ws-1", [])], "ws-1", v())).toBeNull();
    // Two panes, but no team open: the slice is empty.
    expect(maximizeHotkeyTarget(multi, "ws-1", { "ws-1": { select: "pane-2" } })).toBeNull();
  });

  it("returns null when minimizing leaves one visible pane — already full-size", () => {
    // Writing a focus here would be masked by the render (visible-solo never
    // maximizes) but spring a surprise maximize on the next restore.
    const view = v({ select: "pane-2", minimized: ["pane-1"] });
    expect(maximizeHotkeyTarget(multi, "ws-1", view)).toBeNull();
  });

  it("never picks a minimized pane as the maximize target", () => {
    const three = [project("ws-1", [{ id: "pane-1" }, { id: "pane-2" }, { id: "pane-3" }])];
    expect(
      maximizeHotkeyTarget(three, "ws-1", v({ select: "pane-3", minimized: ["pane-3"] })),
    ).toBeNull();
  });

  it("does not maximize a suspended tray pane or count it as visible", () => {
    const projects = [
      project("ws-1", [
        {
          id: "pane-1",
          idle: {
            reason: "suspended",
            at: "2026-07-29T10:00:00.000Z",
          },
        },
        { id: "pane-2" },
      ]),
    ];
    expect(
      maximizeHotkeyTarget(
        projects,
        "ws-1",
        v({ select: "pane-1", suspendedTray: ["pane-1"] }),
      ),
    ).toBeNull();
  });
});

describe("the chords' targets with a member on loan to the maximize", () => {
  // pane-3 minimized, yet its grid's spotlight names it: it is the one in
  // front of the person, and pane-1 is covered behind it.
  const three = [project("ws-1", [{ id: "pane-1" }, { id: "pane-2" }, { id: "pane-3", name: "api" }])];
  const loan = v({ focus: ["pane-3"], minimized: ["pane-3"], select: "pane-3" });

  it("acts on the member on loan — ⌘W, ⇧⌘W, Minimize Agent — not on one it covers", () => {
    expect(paneHotkeyTarget(three, "ws-1", loan, agents)).toEqual({ projectId: "ws-1", paneId: "pane-3", label: "api" });
  });

  it("restores the member on loan by the maximize chord", () => {
    expect(maximizeHotkeyTarget(three, "ws-1", loan)).toEqual({ projectId: "ws-1", paneId: "pane-3" });
  });
});
