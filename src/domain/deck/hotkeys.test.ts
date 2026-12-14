import { describe, expect, it } from "vitest";
import {
  closeHotkeyTarget,
  maximizeHotkeyTarget,
  type PaneTarget,
} from "./hotkeys";
import { v, ws } from "./hotkeys.testSupport";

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

describe("maximizeHotkeyTarget", () => {
  const multi = [ws("ws-1", [{ id: "pane-1" }, { id: "pane-2" }])];

  it("maximizes the selected pane", () => {
    expect(
      maximizeHotkeyTarget(multi, "ws-1", v({ select: "pane-2" })),
    ).toEqual({ wsId: "ws-1", paneId: "pane-2" });
  });

  it("restores the maximized pane even when the selection points elsewhere", () => {
    expect(
      maximizeHotkeyTarget(multi, "ws-1", v({ focus: ["pane-1"], select: "pane-2" })),
    ).toEqual({ wsId: "ws-1", paneId: "pane-1" });
  });

  it("falls back to the selection when the focus entry is stale", () => {
    expect(
      maximizeHotkeyTarget(multi, "ws-1", v({ focus: ["pane-9"], select: "pane-2" })),
    ).toEqual({ wsId: "ws-1", paneId: "pane-2" });
  });

  it("returns null for a solo pane — it is already full-size", () => {
    const solo = [ws("ws-1", [{ id: "pane-1" }])];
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

  it("returns null for an unknown active workspace, an empty one, or the cards level", () => {
    expect(maximizeHotkeyTarget([], "ws-1", {})).toBeNull();
    expect(maximizeHotkeyTarget([ws("ws-1", [])], "ws-1", v())).toBeNull();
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
    const three = [ws("ws-1", [{ id: "pane-1" }, { id: "pane-2" }, { id: "pane-3" }])];
    expect(
      maximizeHotkeyTarget(three, "ws-1", v({ select: "pane-3", minimized: ["pane-3"] })),
    ).toBeNull();
  });

  it("does not maximize a suspended tray pane or count it as visible", () => {
    const workspaces = [
      ws("ws-1", [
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
        workspaces,
        "ws-1",
        v({ select: "pane-1", suspendedTray: ["pane-1"] }),
      ),
    ).toBeNull();
  });
});
