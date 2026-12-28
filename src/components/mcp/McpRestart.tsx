import { useMcpRestart } from "../../app/mcp/useMcpRestart";
import type { McpScope } from "../../domain/mcp";
import { MCP_RESTART_HINT, mcpRestartText } from "../../presentation/mcpWords";

/** The restart of one saved server, and what came of it. */
export function McpRestart({ scope, name }: { scope: McpScope; name: string }) {
  const { state, restart } = useMcpRestart(scope, name);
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
