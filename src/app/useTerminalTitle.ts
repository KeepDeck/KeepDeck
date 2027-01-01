import { useCallback, useSyncExternalStore } from "react";
import type { SessionId } from "../ipc/generated/lifecycle/SessionId";
import { useRuntimePart } from "./runtimeContext";

/** The title `session`'s terminal was last given by its program (OSC 0/2),
 * as the window's terminals told it: none until one is set, or once the
 * terminal is freed. */
export function useTerminalTitle(session: SessionId | null): string | null {
  const terminals = useRuntimePart("terminals");
  const subscribe = useCallback((listener: () => void) => {
    if (session === null) return () => {};
    return terminals.subscribeTitle(session, listener);
  }, [terminals, session]);
  const read = useCallback(() => (session === null ? null : (terminals.facts().titles.get(session) ?? null)), [terminals, session]);
  return useSyncExternalStore(subscribe, read, read);
}
