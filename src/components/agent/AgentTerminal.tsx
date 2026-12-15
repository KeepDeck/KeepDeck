import { useEffect, useRef } from "react";
import type { SessionId } from "../../ipc/generated/lifecycle/SessionId";
import type { HoleForm } from "../../ipc/generated/terminal/HoleForm";
import { useTerminalTitle } from "../../app/useTerminalTitle";
import { TerminalHole } from "../terminal/TerminalHole";
import { TerminalLaunching } from "../terminal/TerminalLaunching";
import { useHoleKeyboard } from "./useHoleKeyboard";
import { usePaneLaunch } from "./usePaneLaunch";

export interface AgentTerminalProps {
  paneId: string;
  /** The session the pane's program runs in, or ran in while its terminal is
   * kept: none before the spawn's answer, or when it failed. */
  session: SessionId | null;
  /** The pane's working directory, which a path link in its terminal opens
   * relative to: none for the app's. */
  cwd?: string | null;
  /** The form its terminal is counted in cells by — its tile's hole's —
   * or none, counted by its hole's box. */
  form: HoleForm | null;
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
 * names the pane. A hole is one session's view, its find bar with it: a new
 * session is shown through a new hole.
 */
export function AgentTerminal({
  paneId,
  session,
  cwd = null,
  form,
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
  const keyboard = useHoleKeyboard(paneId, { visible, selected, keyboardFocusEnabled });

  return (
    <>
      {session !== null && <TerminalHole key={session} session={session} input form={form} keyboard={keyboard} cwd={cwd} />}
      {launching && <TerminalLaunching startupSince={startupSince} startupSlow={startupSlow} onForkStalled={onForkStalled} />}
    </>
  );
}
