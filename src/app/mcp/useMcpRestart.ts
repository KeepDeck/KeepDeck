import { useRef, useState } from "react";
import { mcpScopeKey, type McpServerRef } from "../../domain/mcp";
import type { McpRestartState } from "../../presentation/mcpWords";
import { useRuntimePart } from "../runtimeContext";

/** Restarts belong to saved servers and outlive edits to the open form. */
export function useMcpRestart(server: McpServerRef | null) {
  const mcp = useRuntimePart("mcp");
  const [states, setStates] = useState(() => new Map<string, McpRestartState>());
  const running = useRef(new Set<string>());
  if (!server) return null;

  const { scope, name } = server;
  const key = JSON.stringify([mcpScopeKey(scope), name]);
  const state: McpRestartState = states.get(key) ?? { phase: "idle" };
  const setState = (next: McpRestartState) => setStates((all) => new Map(all).set(key, next));
  const restart = async () => {
    if (running.current.has(key)) return;
    running.current.add(key);
    setState({ phase: "running" });
    try {
      setState({ phase: "done", restarted: await mcp.restart(scope, name) });
    } catch (error) {
      setState({ phase: "failed", reason: error instanceof Error ? error.message : String(error) });
    } finally {
      running.current.delete(key);
    }
  };
  return { state, restart };
}
