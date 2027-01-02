import { invoke } from "@tauri-apps/api/core";
import type { McpScope } from "../domain/mcp";

/** Bring the MCP socket up (idempotent). Resolves to the socket path.
 * Throws on failure — the policy layer decides how loudly to react. */
export async function mcpEnable(): Promise<string> {
  return await invoke<string>("mcp_enable");
}

/** Tear the MCP socket down: stop accepting, disconnect every client,
 * remove the file. Idempotent. */
export async function mcpDisable(): Promise<void> {
  await invoke("mcp_disable");
}

/** Mirrors the Rust `McpConnection`: the stdio invocation an MCP client
 * spawns to reach the deck — command and args SEPARATELY, the shape client
 * configs take (one concatenated string breaks on paths with spaces). */
export interface McpConnection {
  command: string;
  args: string[];
}

/** The connect invocation for this install (the app binary in shim mode), the
 * same for every pane: a shim reads which one it serves from the bridge
 * variable it inherits. */
export async function mcpConnectionCommand(): Promise<McpConnection> {
  return await invoke<McpConnection>("mcp_connection_command");
}

/** Restart a library server wherever panes use it through KeepDeck. Resolves
 * to how many were running; throws when one did not start again. */
export async function mcpRestart(scope: McpScope, name: string): Promise<number> {
  return await invoke<number>("mcp_restart", {
    projectId: scope.kind === "project" ? scope.projectId : null,
    name,
  });
}
