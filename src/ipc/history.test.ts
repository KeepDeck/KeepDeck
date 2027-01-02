import { beforeEach, describe, expect, it, vi } from "vitest";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

import { recentFolders } from "./history";

/** Pins the wire contract with src-tauri/src/recent_folders.rs. */
describe("history ipc", () => {
  beforeEach(() => invoke.mockReset());

  it("recentFolders invokes recent_folders and passes its folders through", async () => {
    const answer = { home: "/Users/me", folders: [{ root: "/repo", sessions: 3, lastAt: 90 }] };
    invoke.mockResolvedValueOnce(answer);
    await expect(recentFolders()).resolves.toEqual(answer);
    expect(invoke).toHaveBeenCalledWith("recent_folders");
  });
});
