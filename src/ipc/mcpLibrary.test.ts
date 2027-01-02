import { beforeEach, describe, expect, it, vi } from "vitest";

/**
 * The invoke-key contract with src-tauri/src/mcp/library.rs. Every other
 * library test mocks THIS module, so nothing else exercises the actual
 * command names and argument keys — the guard the skills wire already
 * needed once (a silently mismatched key shipped, and every call failed).
 */
const tauri = vi.hoisted(() => ({
  invoke: vi.fn(
    async (_command: string, _args?: Record<string, unknown>): Promise<unknown> => null,
  ),
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke: tauri.invoke }));

import { sameMcpScope, type McpScope } from "../domain/mcp";
import { ipcMcpStorage } from "./mcpLibraryStorage";
import {
  deleteMcpServer,
  fetchMcpServers,
  renameMcpServer,
  saveMcpServer,
} from "./mcpLibrary";
import { present } from "@keepdeck/plugin-api/testing";
import { recordOf } from "../testing/values.test-support";

describe("the MCP library invoke-key contract", () => {
  beforeEach(() => {
    tauri.invoke.mockClear();
    tauri.invoke.mockResolvedValue(null);
  });

  it("pins every command name and argument key", async () => {
    tauri.invoke.mockResolvedValueOnce([]);
    await fetchMcpServers();
    expect(tauri.invoke).toHaveBeenLastCalledWith("mcp_library_list");

    await saveMcpServer({ kind: "global" }, "github", "{}", false, null);
    expect(tauri.invoke).toHaveBeenLastCalledWith("mcp_library_save", {
      scope: "global",
      projectId: null,
      name: "github",
      content: "{}",
      expectNew: false,
      writer: null,
    });

    // An agent's write names it, as the store's gate reads a writer.
    await ipcMcpStorage.save({ kind: "global" }, "github", "after", false, null, "before");
    expect(tauri.invoke).toHaveBeenLastCalledWith("mcp_library_save", {
      scope: "global", projectId: null, name: "github", expectNew: false, writer: null,
      content: { expected: "before", replacement: "after" },
    });

    await saveMcpServer({ kind: "project", projectId: "ws-2" }, "fresh", "{}", true, { project: "ws-2", team: "team-1", pane: "pane-4" });
    expect(tauri.invoke).toHaveBeenLastCalledWith("mcp_library_save", {
      scope: "project",
      projectId: "ws-2",
      name: "fresh",
      content: "{}",
      expectNew: true,
      writer: { projectId: "ws-2", team: "team-1", pane: "pane-4" },
    });

    await deleteMcpServer({ kind: "project", projectId: "ws-2" }, "github", null);
    expect(tauri.invoke).toHaveBeenLastCalledWith("mcp_library_delete", {
      scope: "project",
      projectId: "ws-2",
      name: "github",
      writer: null,
    });

    await renameMcpServer({ kind: "global" }, "old", "new", null);
    expect(tauri.invoke).toHaveBeenLastCalledWith("mcp_library_rename", {
      scope: "global",
      projectId: null,
      from: "old",
      to: "new",
      writer: null,
    });
  });

  it("round-trips a scope through the wire and back", async () => {
    // The wire's two columns and the domain's one scope are inverses; a
    // drift between them would file a project server as a global one.
    for (const scope of [
      { kind: "global" },
      { kind: "project", projectId: "ws-7" },
    ] satisfies McpScope[]) {
      await saveMcpServer(scope, "x", "{}", false, null);
      const sent = recordOf(tauri.invoke.mock.lastCall?.[1], "invoke args");
      tauri.invoke.mockResolvedValueOnce([{ ...sent, name: "x", content: "{}" }]);
      const [row] = await ipcMcpStorage.fetch();
      expect(sameMcpScope(present(row, "the fetched server row").scope, scope)).toBe(true);
    }
  });

  it("the storage adapter hands rows up with a domain scope, not wire columns", async () => {
    tauri.invoke.mockResolvedValueOnce([
      { scope: "global", projectId: null, name: "github", content: "{}" },
    ]);
    expect(await ipcMcpStorage.fetch()).toEqual([
      { scope: { kind: "global" }, name: "github", content: "{}" },
    ]);
  });
});
