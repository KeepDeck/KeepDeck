const MODIFIERS: ReadonlySet<string> = new Set(["Shift", "Control", "Alt", "AltGraph", "Meta", "CapsLock", "Fn", "FnLock", "OS"]);

/** The key pressed is a modifier alone, by its DOM `key`: the start of a
 * shortcut, which asks for nothing yet. */
export function isModifierAlone({ key }: { key: string }): boolean {
  return MODIFIERS.has(key);
}
