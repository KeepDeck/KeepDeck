import { useEffect, useRef } from "react";
import { takesKeyboard } from "../../presentation/terminal/terminalView";
import type { HoleKeyboard } from "./TerminalHole";

/**
 * The keyboard of a terminal view no pane holds: its hole's input, the
 * field of its find bar, and the way the keyboard goes back — to its own
 * input. A press in the hole puts the keyboard there (the surface does, as
 * for every hole); the view takes it too when `takesKeyboard` says so as
 * its `input` changes — shown taking input, or armed while shown.
 */
export function useViewKeyboard(input: boolean): HoleKeyboard {
  const textarea = useRef<HTMLTextAreaElement | null>(null);
  const field = useRef<HTMLInputElement | null>(null);
  // A view shown already taking input starts to take it then.
  const was = useRef(false);
  useEffect(() => {
    if (takesKeyboard(was.current, input)) textarea.current?.focus({ preventScroll: true });
    was.current = input;
  }, [input]);
  return { input: textarea, field, giveBack: () => textarea.current?.focus({ preventScroll: true }) };
}
