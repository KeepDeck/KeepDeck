import type { BundledMcpState, McpPageRefusal } from "../domain/mcp";

/** The server dialog's standing framing for a server KeepDeck ships: what
 * the row is, and that it is not the user's to edit. */
export const MCP_BUNDLED_NOTICE =
  "Ships with KeepDeck and updates with it — every agent already has it. Read-only.";

/** What a shipped server's state means — said under its row and in its
 * panel alike, from here. */
export function bundledMcpStateText(state: BundledMcpState): string {
  switch (state) {
    case "pending":
      return "The deck's socket is not up yet — agents are given the server once it is.";
    case "perPane":
      return "Given to each agent pane when it starts, with a secret of its own. Programs outside KeepDeck panes are refused.";
  }
}

/** What became of the last restart asked for in the server's panel. */
export type McpRestartState =
  | { phase: "idle" }
  | { phase: "running" }
  | { phase: "done"; restarted: number }
  | { phase: "failed"; reason: string };

export const MCP_RESTART_HINT =
  "Stop this server and start it again. Agents keep the settings they were opened with.";

export function mcpRestartText(state: McpRestartState): string {
  switch (state.phase) {
    case "idle":
      return "";
    case "running":
      return "Restarting…";
    case "failed":
      return `Did not restart: ${state.reason}`;
    case "done":
      if (state.restarted === 0) {
        return "KeepDeck is not running this server. It starts when an agent first uses it; without Share connection an agent may run its own.";
      }
      return state.restarted === 1 ? "Restarted." : `Restarted ${state.restarted} running copies.`;
  }
}

/** What the settings row says about the transport: a problem whenever there
 * is one, else whether it is up yet, and who it serves. Never silent: "no
 * row" would read as "no server". */
export function mcpTransportLine(socket: string | null, error: string | null): string {
  if (error !== null) return `The MCP transport reported a problem: ${error}`;
  if (socket === null) return "The server is coming up.";
  return "The server is up. Agent panes started here are given it, each with a secret of its own; programs outside KeepDeck panes are refused.";
}

/** The sentence an MCP client is told for the one refusal the page makes
 * itself. The socket door words its own refusals (src-tauri/src/mcp/bridge.rs). */
export function mcpRefusalText(reason: McpPageRefusal): string {
  switch (reason) {
    case "pane-gone":
      return "the KeepDeck pane this connection speaks for has closed";
  }
}
