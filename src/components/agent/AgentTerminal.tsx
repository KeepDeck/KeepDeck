import { useCallback, useEffect, useRef, useState } from "react";
import type { SessionId } from "../../ipc/generated/lifecycle/SessionId";
import { useRuntimePart } from "../../app/runtimeContext";
import { useTerminalTitle } from "../../app/useTerminalTitle";
import { usePaneInputFocus, type PaneKeyboard } from "../../presentation/usePaneInputFocus";
import { TerminalHole } from "../terminal/TerminalHole";
import { TerminalLaunching } from "../terminal/TerminalLaunching";
import { usePaneLaunch } from "./usePaneLaunch";

export interface AgentTerminalProps {
  paneId: string;
  /** The session the pane's program runs in, or ran in while its terminal is
   * kept: none before the spawn's answer, or when it failed. */
  session: SessionId | null;
  /** The pane's working directory, which a path link in its terminal opens
   * relative to: none for the app's. */
  cwd?: string | null;
  /** Whether this pane is currently on screen (active workspace, not hidden). */
  visible: boolean;
  /** The highlighted pane — its terminal takes the keyboard while on screen. */
  selected: boolean;
  /** False while a modal or covering dock owns keyboard interaction. */
  keyboardFocusEnabled: boolean;
  /** The program ended, with its exit code (null if unknown). `replayed` is
   * true for the registry's re-announce to a remounted view. */
  onExit(code: number | null, replayed: boolean): void;
  /** The spawn itself failed — there is no process. `replayed` as for
   * `onExit`. */
  onSpawnError(message: string, replayed: boolean): void;
  /** The program set its terminal's title (OSC 0/2) — drives auto-naming. */
  onTitle(title: string): void;
  /** When this pane's continuation began waiting to paint; absent for a
   * start nobody is counting. */
  startupSince?: number;
  /** The application has judged this wait longer than a healthy start. */
  startupSlow?: boolean;
  /** Fork the session this pane is bound to, offered beside the slow-start
   * notice. */
  onForkStalled?: () => void;
}

/**
 * An agent's terminal in its pane: the hole its session's terminal shows
 * through, once there is a session, and the launch overlay over it until
 * the program speaks. The hole's input holds the keyboard while the pane is
 * the selected one on screen and nothing covers it; the terminal's title
 * names the pane.
 */
export function AgentTerminal({
  paneId,
  session,
  cwd = null,
  visible,
  selected,
  keyboardFocusEnabled,
  onExit,
  onSpawnError,
  onTitle,
  startupSince,
  startupSlow,
  onForkStalled,
}: AgentTerminalProps) {
  const launching = usePaneLaunch(paneId, session, { onExit, onSpawnError });
  const title = useTerminalTitle(session);
  const named = useRef(onTitle);
  named.current = onTitle;
  useEffect(() => {
    if (title !== null) named.current(title);
  }, [title]);

  // The hole's input, and a new version of it each time a hole mounts one:
  // a terminal shown again takes the keyboard again.
  const input = useRef<HTMLTextAreaElement | null>(null);
  const [inputVersion, setInputVersion] = useState(0);
  const holdInput = useCallback((element: HTMLTextAreaElement | null) => {
    input.current = element;
    if (element) setInputVersion((version) => version + 1);
  }, []);
  const keyboard: PaneKeyboard = {
    take: () => input.current?.focus({ preventScroll: true }),
    release: () => input.current?.blur(),
  };
  usePaneInputFocus(useRuntimePart("paneInputFocus"), paneId, inputVersion > 0 && visible && selected && keyboardFocusEnabled, inputVersion, keyboard);

  return (
    <>
      {session !== null && <TerminalHole session={session} input={holdInput} cwd={cwd} />}
      {launching && <TerminalLaunching startupSince={startupSince} startupSlow={startupSlow} onForkStalled={onForkStalled} />}
    </>
  );
}
