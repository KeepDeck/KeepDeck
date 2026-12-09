import type { Ref } from "react";
import { PaneHintView } from "@keepdeck/terminal-kit";
import type { SessionId } from "../../ipc/generated/lifecycle/SessionId";
import { useTerminalHole } from "../../app/useTerminalHole";
import { useHoleLinks } from "./terminalLinks";

/**
 * A hole in the page that `session`'s terminal shows through: the window's
 * display draws it in a layer below the page, at the box the terminal
 * surface measures off this element, so the hole itself draws nothing but
 * the hint a click on a link gets. Its input is where the keyboard and the
 * IME are focused, never seen — handed to whoever gives the hole the
 * keyboard through `input`. A path link in it opens relative to `cwd`.
 */
export function TerminalHole({ session, input, cwd }: { session: SessionId; input: Ref<HTMLTextAreaElement>; cwd: string | null }) {
  const { links, hint } = useHoleLinks(cwd);
  const hole = useTerminalHole(session, links);
  return (
    <div className="terminal-hole" ref={hole}>
      <textarea
        ref={input}
        className="terminal-hole__input"
        aria-hidden
        tabIndex={-1}
        autoCapitalize="off"
        autoComplete="off"
        autoCorrect="off"
        spellCheck={false}
      />
      <PaneHintView hint={hint} />
    </div>
  );
}
