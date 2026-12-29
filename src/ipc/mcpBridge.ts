import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { McpCaller } from "../domain/mcp";

/**
 * The MCP socket's webview leg. A socket client's request line arrives as a
 * `deck://mcp/request` event; the answer goes back through `mcp_respond`,
 * where the parked connection thread picks it up by correlation id. The
 * constant mirrors `MCP_REQUEST_EVENT` in src-tauri/src/mcp/bridge.rs.
 */
export const MCP_REQUEST_EVENT = "deck://mcp/request";

/** Mirrors the Rust `McpRequest` (camelCase). */
export interface McpRequest extends McpCaller {
  id: number;
  line: string;
  challenge?: string;
}

/** Subscribe to socket requests; resolves to the unlisten function. */
export function onMcpRequest(
  handler: (request: McpRequest) => void,
): Promise<() => void> {
  return listen<McpRequest>(MCP_REQUEST_EVENT, (event) => handler(event.payload));
}

export interface ReviewSeat {
  pane: string;
  session: number;
  workspace: string;
  instance: string;
  team: string;
  assignment: string;
  role: string;
  roleId: string | null;
  shared: boolean;
  panel?: "terminal" | "worker";
  epoch: string;
}

export async function publishReviewSeats(page: number, sequence: number, seats: ReviewSeat[]): Promise<void> {
  await invoke("mcp_review_seats", { page, sequence, seats });
}

/** The page can approve only the invocation the bridge already holds. */
export async function admitMcp(id: number, challenge: string, name: string | null, epoch: string | null): Promise<void> {
  await invoke("mcp_admit", { id, challenge, name, epoch });
}

/** Return a request's reply line to its parked socket connection. */
export async function respondMcp(id: number, reply: string): Promise<void> {
  await invoke("mcp_respond", { id, reply });
}
