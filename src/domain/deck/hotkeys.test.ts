import { describe, expect, it } from "vitest";
import { closeHotkeyTarget, type PaneTarget } from "./hotkeys";
import { ws } from "./hotkeys.testSupport";

describe("closeHotkeyTarget", () => {
  const api: PaneTarget = { wsId: "ws-1", paneId: "pane-1", label: "api" };

  it("closes the agent the stage names, by the label it gives", () => {
    const workspaces = [ws("ws-1", [{ id: "pane-1" }, { id: "pane-2" }])];
    expect(closeHotkeyTarget(workspaces, "ws-1", api)).toEqual({
      kind: "agent",
      wsId: "ws-1",
      paneId: "pane-1",
      label: "api",
    });
  });

  it("closes nothing when the stage names no agent", () => {
    // Several panes and no target among them; and a team with nobody on
    // it, which is still a team: the workspace is not empty.
    expect(closeHotkeyTarget([ws("ws-1", [{ id: "pane-1" }, { id: "pane-2" }])], "ws-1", null)).toBeNull();
    expect(closeHotkeyTarget([ws("ws-1", [])], "ws-1", null)).toBeNull();
  });

  it("targets the workspace itself only when it has neither panes nor teams", () => {
    expect(closeHotkeyTarget([ws("ws-1", [], [])], "ws-1", null)).toEqual({
      kind: "workspace",
      wsId: "ws-1",
    });
  });

  it("returns null for an unknown active workspace", () => {
    expect(closeHotkeyTarget([], "ws-1", null)).toBeNull();
    expect(closeHotkeyTarget([ws("ws-2", [{ id: "pane-1" }])], "ws-1", api)).toBeNull();
  });
});
