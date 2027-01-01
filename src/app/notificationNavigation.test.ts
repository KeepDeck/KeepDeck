import { describe, expect, it, vi } from "vitest";
import { createWorkspaceInstance } from "../domain/workspaceInstance";
import {
  settingsSectionForNotification,
  followPluginNotification,
  workspaceForNotification,
} from "./notificationNavigation";

describe("settingsSectionForNotification", () => {
  const instance = createWorkspaceInstance();
  it("opens an untargeted plugin notification on that plugin's settings", () => {
    expect(
      settingsSectionForNotification({
        type: "plugin",
        pluginId: "keepdeck.kimi",
      }),
    ).toBe("plugin:keepdeck.kimi");
  });

  it("leaves workspace, dock and pane targets to their precise navigation", () => {
    expect(
      settingsSectionForNotification({
        type: "plugin",
        pluginId: "keepdeck.git",
        workspace: { id: "ws-1", instance },
      }),
    ).toBeNull();
    expect(
      settingsSectionForNotification({
        type: "plugin",
        pluginId: "keepdeck.git",
        viewId: "status",
      }),
    ).toBeNull();
    expect(
      settingsSectionForNotification({
        type: "pane",
        workspace: { id: "ws-1", instance },
        paneId: "pane-1",
      }),
    ).toBeNull();
  });

  it("falls back to plugin settings when a precise target is stale", () => {
    expect(
      settingsSectionForNotification(
        {
          type: "plugin",
          pluginId: "keepdeck.git",
          workspace: {
            id: "gone-workspace",
            instance: createWorkspaceInstance(),
          },
        },
        false,
      ),
    ).toBe("plugin:keepdeck.git");
    expect(
      settingsSectionForNotification(
        {
          type: "plugin",
          pluginId: "keepdeck.git",
          viewId: "gone-tab",
        },
        false,
      ),
    ).toBe("plugin:keepdeck.git");
  });

  it("keeps app notifications mapped to Updates", () => {
    expect(settingsSectionForNotification({ type: "app" })).toBe("updates");
  });
});

describe("workspaceForNotification", () => {
  it("rejects an old lifetime after the public id is reused", () => {
    const oldInstance = createWorkspaceInstance();
    const current = {
      id: "ws-3",
      instance: createWorkspaceInstance(),
      name: "new",
      folders: [{ id: "root", path: "/repo" }],
      worktreeBaseDir: null,
      panes: [],
    };

    expect(
      workspaceForNotification([current], {
        id: "ws-3",
        instance: oldInstance,
      }),
    ).toBeNull();
    expect(
      workspaceForNotification([current], {
        id: "ws-3",
        instance: current.instance,
      }),
    ).toBe(current);
  });

  it("never attaches an unresolved plugin target to a future workspace", () => {
    const current = {
      id: "ws-3",
      instance: createWorkspaceInstance(),
      name: "new",
      folders: [{ id: "root", path: "/repo" }],
      worktreeBaseDir: null,
      panes: [],
    };
    expect(
      workspaceForNotification([current], {
        id: "ws-3",
        instance: createWorkspaceInstance(),
      }),
    ).toBeNull();
  });
});

describe("followPluginNotification", () => {
  it("uses the current workspace for an untargeted view and rejects stale targets", () => {
    const ref = { id: "ws-3", instance: createWorkspaceInstance() };
    const state = {
      activeId: ref.id,
      workspaces: [{ ...ref, name: "ws", folders: [], worktreeBaseDir: null, panes: [] }],
    };
    const reveal = vi.fn(() => true);
    const select = vi.fn();
    const source = { type: "plugin" as const, pluginId: "keepdeck.git", viewId: "changes" };
    const stale = { ...ref, instance: createWorkspaceInstance() };
    expect(followPluginNotification({ ...source, workspace: stale }, state, reveal, select)).toBe(false);
    expect(reveal).not.toHaveBeenCalled();
    expect(followPluginNotification(source, state, reveal, select)).toBe(true);
    expect(reveal).toHaveBeenCalledExactlyOnceWith(ref, source.pluginId, source.viewId);
    expect(select).not.toHaveBeenCalled();
  });
});
