import { useEffect, useMemo, useRef, useState } from "react";
import { mcpScopeKey, type McpServerRef } from "../../domain/mcp";
import type { McpRestartState } from "../../presentation/mcpWords";
import { useRuntimePart } from "../runtimeContext";

const keyOf = ({ scope, name }: McpServerRef) => JSON.stringify([mcpScopeKey(scope), name]);

/** Restarts belong to saved servers and outlive edits to the open form. */
export function useMcpRestart(server: McpServerRef | null, servers: readonly McpServerRef[] | null) {
  const mcp = useRuntimePart("mcp");
  const [states, setStates] = useState(() => new Map<string, McpRestartState>());
  const running = useRef(new Map<string, symbol>());
  const keys = useMemo(() => new Set(servers?.map(keyOf)), [servers]);
  useEffect(() => {
    // A replacement may reuse the name before the old restart finishes.
    for (const key of running.current.keys()) {
      if (!keys.has(key)) running.current.delete(key);
    }
    setStates((all) => {
      const kept = new Map([...all].filter(([key]) => keys.has(key)));
      return kept.size === all.size ? all : kept;
    });
  }, [keys]);
  if (!server) return null;

  const { scope, name } = server;
  const key = keyOf(server);
  if (!keys.has(key)) return null;
  const state: McpRestartState = states.get(key) ?? { phase: "idle" };
  const setState = (next: McpRestartState) => setStates((all) => new Map(all).set(key, next));
  const restart = async () => {
    if (running.current.has(key)) return;
    const attempt = Symbol();
    running.current.set(key, attempt);
    setState({ phase: "running" });
    let outcome: McpRestartState;
    try {
      outcome = { phase: "done", restarted: await mcp.restart(scope, name) };
    } catch (error) {
      outcome = { phase: "failed", reason: error instanceof Error ? error.message : String(error) };
    }
    if (running.current.get(key) !== attempt) return;
    running.current.delete(key);
    setState(outcome);
  };
  return { state, restart };
}
