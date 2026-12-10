import { useCallback, useRef, useState } from "react";
import { useRuntimePart } from "../../app/runtimeContext";
import { holdsKeyboard } from "../../presentation/terminal/paneTerminalView";
import { usePaneInputFocus, type PaneKeyboard } from "../../presentation/usePaneInputFocus";
import type { HoleKeyboard } from "../terminal/TerminalHole";

/** Where a pane stands for the keyboard, but its hole's input. */
export type PaneKeyboardPlace = { visible: boolean; selected: boolean; keyboardFocusEnabled: boolean };

/**
 * A pane hole's keyboard: the callback its hole hands its input to, the
 * ref of its find bar's field, and the way the keyboard goes back to the
 * pane. The input is focused while the pane holds the keyboard
 * (`holdsKeyboard`) — unless the field holds it already: a click into the
 * open bar of a pane not selected yet keeps its caret there — and both are
 * blurred when the pane lets go, so typing never goes to a field out of
 * sight under a covering dock. Each input a hole mounts is a new one, so a
 * terminal shown again takes the keyboard again.
 */
export function useHoleKeyboard(paneId: string, place: PaneKeyboardPlace): HoleKeyboard {
  const input = useRef<HTMLTextAreaElement | null>(null);
  const field = useRef<HTMLInputElement | null>(null);
  const [inputVersion, setInputVersion] = useState(0);
  const holdInput = useCallback((element: HTMLTextAreaElement | null) => {
    input.current = element;
    if (element) setInputVersion((version) => version + 1);
  }, []);
  const paneInputFocus = useRuntimePart("paneInputFocus");
  const keyboard: PaneKeyboard = {
    take: () => {
      if (field.current === null || field.current !== document.activeElement) input.current?.focus({ preventScroll: true });
    },
    release: () => {
      input.current?.blur();
      field.current?.blur();
    },
  };
  usePaneInputFocus(paneInputFocus, paneId, holdsKeyboard({ input: inputVersion > 0, ...place }), inputVersion, keyboard);
  return { input: holdInput, field, giveBack: () => paneInputFocus.requestFocus(paneId) };
}
