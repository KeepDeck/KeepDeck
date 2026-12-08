import { useEffect, useRef, useState } from "react";
import type { SessionId } from "../../ipc/generated/lifecycle/SessionId";
import { usePaneTerminal } from "../../app/usePaneTerminal";

/** What a pane hears of its program's run, as the session registry tells
 * it. `replayed` is true for the registry's re-announce to a view mounted
 * again, not a live event — once-per-death reactions skip those. */
export interface PaneRunListener {
  onExit(code: number | null, replayed: boolean): void;
  onSpawnError(message: string, replayed: boolean): void;
}

/**
 * Whether `paneId`'s program has yet to speak — the launch overlay's
 * question — heard from the session registry while the pane is mounted,
 * with its program's death and a spawn that failed handed to `listener`.
 * A new session (`session`) has not spoken until it says so; a program
 * that ends, or never started, is not launching any more either.
 */
export function usePaneLaunch(paneId: string, session: SessionId | null, listener: PaneRunListener): boolean {
  const terminal = usePaneTerminal();
  const [launching, setLaunching] = useState(() => !terminal.isLaunched(paneId));
  // Latched: the effect is the pane's and its session's, not the callbacks'.
  const heard = useRef(listener);
  heard.current = listener;
  useEffect(() => {
    setLaunching(!terminal.isLaunched(paneId));
    return terminal.attach(paneId, {
      // A pane's terminal reads its program's bytes in the window's core;
      // none come to the page.
      onOutput: () => {},
      onExit: (code, replayed) => {
        setLaunching(false);
        heard.current.onExit(code, replayed);
      },
      onSpawnError: (message, replayed) => {
        setLaunching(false);
        heard.current.onSpawnError(message, replayed);
      },
      onLaunched: () => setLaunching(false),
      onReady: () => {},
    });
  }, [terminal, paneId, session]);
  return launching;
}
