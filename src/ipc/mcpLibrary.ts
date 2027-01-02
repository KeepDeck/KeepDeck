import type { McpAccountState } from "./generated/mcp/McpAccountState";
import { invoke } from "@tauri-apps/api/core";
import type { WriteSource } from "../domain/lifecycle";
import type { McpScope } from "../domain/mcp";
import { writerWire } from "./writeSource";

/** One stored library server (mirrors the Rust `McpServerDto`). */
export interface StoredMcpServer {
  scope: "global" | "project";
  projectId: string | null;
  name: string;
  content: string;
  login?: McpAccountState;
}

/** A scope in the shape the wire carries. Typed as the stored row's own two
 * fields, not an inferred literal, so this and the domain's `mcpScopeOf` —
 * which is exactly its inverse — cannot drift apart silently; the round trip
 * is pinned in this module's suite. */
const wire = (scope: McpScope): Pick<StoredMcpServer, "scope" | "projectId"> =>
  scope.kind === "global"
    ? { scope: "global", projectId: null }
    : { scope: "project", projectId: scope.projectId };

/** The raw library read — THROWS on a backend error, for callers that must
 * tell "empty" from "unreachable". */
export async function fetchMcpServers(): Promise<StoredMcpServer[]> {
  return await invoke<StoredMcpServer[]>("mcp_library_list");
}

/** Write one server's file. `expectNew` says this is a CREATE, and the
 * backend then refuses a name that is already taken — the check that cannot
 * be skipped by a read that failed. Throws on failure. */
export async function saveMcpServer(
  scope: McpScope,
  name: string,
  content: string,
  expectNew: boolean,
  writer: WriteSource | null,
  expected?: string,
): Promise<void> {
  await invoke("mcp_library_save", {
    ...wire(scope), name, expectNew, writer: writerWire(writer),
    content: expected === undefined ? content : { expected, replacement: content },
  });
}

/** Remove one server's file. Throws on failure. */
export async function deleteMcpServer(scope: McpScope, name: string, writer: WriteSource | null): Promise<void> {
  await invoke("mcp_library_delete", { ...wire(scope), name, writer: writerWire(writer) });
}

/** Rename one server by moving its file. Throws on failure (a name collision
 * included). */
export async function renameMcpServer(scope: McpScope, from: string, to: string, writer: WriteSource | null): Promise<void> {
  await invoke("mcp_library_rename", { ...wire(scope), from, to, writer: writerWire(writer) });
}
