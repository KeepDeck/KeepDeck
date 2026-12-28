import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { mcpScopeKey, type McpServerRef } from "../../domain/mcp";
import type { McpRestartState } from "../../presentation/mcpWords";
import { useRuntimePart } from "../runtimeContext";

const keyOf = ({ scope, name }: McpServerRef) => JSON.stringify([mcpScopeKey(scope), name]);
const outdated = Symbol("outdated library entry");

/** Restarts belong to saved servers and outlive edits to the open form. */
export function useMcpRestart(
  server: McpServerRef | null,
  servers: readonly McpServerRef[] | null,
  { listTrusted, vanished }: { listTrusted: boolean; vanished: boolean },
) {
  const mcp = useRuntimePart("mcp");
  const library = useRuntimePart("mcpLibrary");
  const [states, setStates] = useState(() => new Map<string, McpRestartState | typeof outdated>());
  // Event handlers need the same snapshot synchronously, before React renders.
  const latest = useRef(states);
  const publish = useCallback((next: typeof states) => {
    latest.current = next;
    setStates(next);
  }, []);
  const keys = useMemo(() => new Set(servers?.map(keyOf)), [servers]);
  // Invalidate late replies immediately. Also block the old row while a
  // replacement or removal is known but the list still shows that row.
  useEffect(() => library.subscribe((change) => {
    if (!change) return;
    const next = new Map(latest.current);
    if (change.removed) next.set(keyOf(change.removed), outdated);
    if (change.added) {
      const key = keyOf(change.added);
      if (keys.has(key)) next.set(key, outdated);
      else next.delete(key);
    }
    publish(next);
  }), [library, keys, publish]);
  // A dirty draft can outlive its server. Keep that absence across a failed
  // refresh or a pending save, when the list cannot establish it again.
  const missing = server && vanished ? keyOf(server) : null;
  useEffect(() => {
    if (!listTrusted) return;
    const all = latest.current;
    const kept = new Map([...all].filter(([key, state]) => keys.has(key) && state !== outdated));
    if (missing) kept.set(missing, outdated);
    if (kept.size !== all.size || (missing && all.get(missing) !== outdated)) publish(kept);
  }, [keys, listTrusted, missing, publish]);
  if (!server || vanished) return null;

  const { scope, name } = server;
  const key = keyOf(server);
  const state: McpRestartState | typeof outdated = states.get(key) ?? { phase: "idle" };
  if (state === outdated) return null;
  const restart = async () => {
    const current = latest.current.get(key);
    if (current === outdated || current?.phase === "running") return;
    const attempt = { phase: "running" } as const;
    publish(new Map(latest.current).set(key, attempt));
    let outcome: McpRestartState;
    try {
      outcome = { phase: "done", restarted: await mcp.restart(scope, name) };
    } catch (error) {
      outcome = { phase: "failed", reason: error instanceof Error ? error.message : String(error) };
    }
    if (latest.current.get(key) === attempt) publish(new Map(latest.current).set(key, outcome));
  };
  return { state, restart };
}
