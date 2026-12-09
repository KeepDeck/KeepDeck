import { useCallback, useRef, useState } from "react";
import { useRuntimePart } from "../../app/runtimeContext";
import { holdsKeyboard } from "../../presentation/terminal/paneTerminalView";
import { usePaneInputFocus, type PaneKeyboard } from "../../presentation/usePaneInputFocus";

/** Where a pane stands for the keyboard, but its hole's input. */
export type PaneKeyboardPlace = { visible: boolean; selected: boolean; keyboardFocusEnabled: boolean };

/**
 * A pane hole's keyboard: the callback its hole hands its input to, and the
 * input focused while the pane holds the keyboard (`holdsKeyboard`) and
 * blurred when it lets go. Each input a hole mounts is a new one, so a
 * terminal shown again takes the keyboard again.
 */
export function useHoleKeyboard(paneId: string, place: PaneKeyboardPlace): (element: HTMLTextAreaElement | null) => void {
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
  usePaneInputFocus(useRuntimePart("paneInputFocus"), paneId, holdsKeyboard({ input: inputVersion > 0, ...place }), inputVersion, keyboard);
  return holdInput;
}
