import { logOf, type RunSession } from "../domain";
import { getRuntime } from "../runtime";

/**
 * The log of one run: its terminal, which the host keeps and draws through
 * its terminal view — selection, copy, find, links (a path relative to the
 * run's worktree), scrolling are the host's, as in an agent's pane. The
 * terminal outlives the program, so the log stays after an exit and across
 * a switch to another run; a restart shows a fresh one. A spawn that failed
 * says why in the box instead.
 *
 * READ-ONLY BY DEFAULT (`input` false): nothing the person does in the log
 * reaches the program — it stays a copyable artifact that can't be typed
 * into by accident. Armed (`input` true, offered only while it runs), what
 * they type goes straight to the program (answer a `(Y/n)` prompt, Ctrl-C,
 * arrows, a full TUI), and the view takes the keyboard.
 *
 * The host draws the terminal below the page: the box paints nothing over it.
 */
export function RunLog({ session, input }: { session: RunSession; input: boolean }) {
  const { TerminalView } = getRuntime().ctx.ui;
  const log = logOf(session);
  return (
    <div className="run__log">
      {log.kind === "terminal" && <TerminalView terminal={log.terminal} input={input} cwd={session.worktree} />}
      {log.kind === "failed" && <div className="run__logfail kd-selectable">{log.text}</div>}
    </div>
  );
}
