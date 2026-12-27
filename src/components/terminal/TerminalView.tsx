import type { SessionId } from "../../ipc/generated/lifecycle/SessionId";
import { TerminalHole } from "./TerminalHole";
import { useViewKeyboard } from "./useViewKeyboard";

/**
 * A terminal shown where it is rendered, as a pane shows an agent's: the
 * hole `session`'s terminal shows through, filling the box it is put in,
 * its find bar over it and its links opened relative to `cwd`. The
 * keyboard is its own (`useViewKeyboard`), since no pane holds it; what the
 * person does in it reaches the program only while `input` says so — off,
 * it still selects, copies, finds and scrolls. It is no tile's: its
 * terminal is counted by its box.
 *
 * The terminal is drawn below the page: whatever holds the view paints
 * nothing over it.
 */
export function TerminalView({ session, input, autoFocus = true, cwd }: { session: SessionId; input: boolean; autoFocus?: boolean; cwd: string }) {
  const keyboard = useViewKeyboard(input && autoFocus);
  return (
    <div className="terminal-view">
      <TerminalHole session={session} input={input} form={null} keyboard={keyboard} cwd={cwd} />
    </div>
  );
}
