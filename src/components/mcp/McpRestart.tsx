import { MCP_RESTART_HINT, mcpRestartText, type McpRestartState } from "../../presentation/mcpWords";

/** The restart of one saved server, and what came of it. */
export function McpRestart({ state, restart }: { state: McpRestartState; restart(): Promise<void> }) {
  return (
    <>
      <button
        type="button"
        className="form__cancel mcp-restart"
        title={MCP_RESTART_HINT}
        disabled={state.phase === "running"}
        onClick={() => void restart()}
      >
        Restart
      </button>
      <span className="library__outcome kd-selectable" role="status">
        {mcpRestartText(state)}
      </span>
    </>
  );
}
