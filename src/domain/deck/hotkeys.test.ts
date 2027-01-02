import { describe, expect, it } from "vitest";
import { closeHotkeyTarget, type PaneTarget } from "./hotkeys";
import { project } from "./hotkeys.testSupport";

describe("closeHotkeyTarget", () => {
  const api: PaneTarget = { projectId: "ws-1", paneId: "pane-1", label: "api" };

  it("closes the agent the stage names, by the label it gives", () => {
    const projects = [project("ws-1", [{ id: "pane-1" }, { id: "pane-2" }])];
    expect(closeHotkeyTarget(projects, "ws-1", api)).toEqual({
      kind: "agent",
      projectId: "ws-1",
      paneId: "pane-1",
      label: "api",
    });
  });

  it("closes nothing when the stage names no agent", () => {
    // Several panes and no target among them; and a team with nobody on
    // it, which is still a team: the project is not empty.
    expect(closeHotkeyTarget([project("ws-1", [{ id: "pane-1" }, { id: "pane-2" }])], "ws-1", null)).toBeNull();
    expect(closeHotkeyTarget([project("ws-1", [])], "ws-1", null)).toBeNull();
  });

  it("targets the project itself only when it has neither panes nor teams", () => {
    expect(closeHotkeyTarget([project("ws-1", [], [])], "ws-1", null)).toEqual({
      kind: "project",
      projectId: "ws-1",
    });
  });

  it("returns null for an unknown active project", () => {
    expect(closeHotkeyTarget([], "ws-1", null)).toBeNull();
    expect(closeHotkeyTarget([project("ws-2", [{ id: "pane-1" }])], "ws-1", api)).toBeNull();
  });
});
