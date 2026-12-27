import type { Ref, RefObject } from "react";
import { PaneHintView } from "@keepdeck/terminal-kit";
import type { SessionId } from "../../ipc/generated/lifecycle/SessionId";
import type { HoleForm } from "../../ipc/generated/terminal/HoleForm";
import { useTerminalHole } from "../../app/useTerminalHole";
import { FindBar } from "./FindBar";
import { useHoleLinks } from "./useHoleLinks";
import { useFindBar } from "./useFindBar";
import { useHoleStatus } from "./useHoleStatus";

/** A hole's keyboard, as whoever gives its pane the keyboard holds it: the
 * ref its input is handed to, the ref of its find bar's field, and the way
 * the keyboard goes back to the pane. */
export interface HoleKeyboard {
  input: Ref<HTMLTextAreaElement>;
  field: RefObject<HTMLInputElement | null>;
  giveBack(): void;
}

/**
 * A hole in the page that `session`'s terminal shows through: the window's
 * display draws it in a layer below the page, at the box the terminal
 * surface measures off this element, so the hole itself draws nothing but
 * the hint a click on a link gets and, in its bottom left, one thing at a
 * time: why a copy was refused, that its terminal's history lost lines, that
 * the frame it is to show could not be read or is late — the last one stays
 * under it. Its input is where the keyboard and the
 * IME are focused, never seen — handed to whoever gives the hole the
 * keyboard through `keyboard`; what the person writes there reaches the
 * program only while `input` says so. Its terminal is counted in cells by
 * `form`, its tile's hole's form, and by its box while it has none. A path
 * link in it opens relative to `cwd`.
 * Its find bar, which its Cmd+F opens, floats beside it, over the
 * terminal's top right: outside the hole, so the hole's pointer and focus
 * never reach it, and out of its flow, so it takes no rows from the
 * terminal.
 */
export function TerminalHole({ session, input, form, keyboard, cwd }: { session: SessionId; input: boolean; form: HoleForm | null; keyboard: HoleKeyboard; cwd: string | null }) {
  const { links, hint } = useHoleLinks(cwd);
  const status = useHoleStatus(session);
  // The hole and its bar call on each other: the hole's Cmd+F and its
  // view's findings go to the bar, the bar's searches to the hole's view.
  const hole = useTerminalHole(session, input, form, { ...links, ...status.told, findBar: () => bar.root.current, find: () => bar.find(), found: (findings) => bar.found(findings) });
  const bar = useFindBar(hole.search, keyboard.field, keyboard.giveBack);
  return (
    <>
      <div className="terminal-hole" ref={hole.ref}>
        <textarea
          ref={keyboard.input}
          className="terminal-hole__input"
          aria-hidden
          tabIndex={-1}
          autoCapitalize="off"
          autoComplete="off"
          autoCorrect="off"
          spellCheck={false}
        />
        {status.words !== null && (
          <div className="terminal-hole__status" role="status">
            {status.words}
          </div>
        )}
        <PaneHintView hint={hint} />
      </div>
      {bar.view && (
        <FindBar view={bar.view} root={bar.root} field={keyboard.field} onType={bar.type} onToggle={bar.toggle} onStep={bar.step} onClose={bar.close} onKey={bar.key} onPress={bar.press} />
      )}
    </>
  );
}
