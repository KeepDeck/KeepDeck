/** Whether a key event's target is somewhere text is typed — a field, an
 * area, an editable region: there a letter is text, never a shortcut. */
export function isTypingTarget(target: EventTarget | null): boolean {
  return target instanceof Element && target.closest("input, textarea, [contenteditable='true']") !== null;
}

/** Whether a key event's target is an open picker's: its trigger, or the
 * list or menu it opened. The arrows are the picker's there. */
export function isOpenPickerTarget(target: EventTarget | null): boolean {
  return target instanceof Element && target.closest("[aria-haspopup][aria-expanded='true'], [role='listbox'], [role='menu']") !== null;
}
