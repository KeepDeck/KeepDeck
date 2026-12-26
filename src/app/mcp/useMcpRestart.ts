import { useState } from "react";
import type { McpScope } from "../../domain/mcp";
import type { McpRestartState } from "../../presentation/mcpWords";
import { useRuntimePart } from "../runtimeContext";

/** One server's restart, as its panel shows it. */
export function useMcpRestart(scope: McpScope, name: string) {
  const mcp = useRuntimePart("mcp");
  const [state, setState] = useState<McpRestartState>({ phase: "idle" });
  const restart = async () => {
    setState({ phase: "running" });
    try {
      setState({ phase: "done", restarted: await mcp.restart(scope, name) });
    } catch (error) {
      setState({ phase: "failed", reason: error instanceof Error ? error.message : String(error) });
    }
  };
  return { state, restart };
}
