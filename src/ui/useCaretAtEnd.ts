import { useLayoutEffect, type RefObject } from "react";

/** Give a text field the keyboard each time `focus` is another number — 0
 * asks for nothing — its caret at the END of what is in it, where a person
 * goes on from. WebKit's autofocus lands a textarea's caret at the start,
 * which reads as "type over the beginning". */
export function useCaretAtEnd(field: RefObject<HTMLInputElement | HTMLTextAreaElement | null>, focus: number): void {
  useLayoutEffect(() => {
    const node = field.current;
    if (!node || focus === 0) return;
    node.focus();
    const end = node.value.length;
    node.setSelectionRange(end, end);
  }, [field, focus]);
}
