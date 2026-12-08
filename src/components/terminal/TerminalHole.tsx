import type { SessionId } from "../../ipc/generated/lifecycle/SessionId";
import { useTerminalHole } from "../../app/useTerminalHole";

/**
 * A hole in the page that `session`'s terminal shows through: the window's
 * display draws it in a layer below the page, at the box the terminal
 * surface measures off this element, so the hole itself draws nothing. Its
 * input is where the keyboard and the IME are focused, never seen.
 */
export function TerminalHole({ session }: { session: SessionId }) {
  const hole = useTerminalHole(session);
  return (
    <div className="terminal-hole" ref={hole}>
      <textarea
        className="terminal-hole__input"
        aria-hidden
        tabIndex={-1}
        autoCapitalize="off"
        autoComplete="off"
        autoCorrect="off"
        spellCheck={false}
      />
    </div>
  );
}
