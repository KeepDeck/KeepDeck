/**
 * A task's key as a text names it, `task-12`. Rust owns the shape
 * (`is_task_key`), and what counts as a key inside a text is one list of
 * cases both sides read (`keys_in_text.json` in the tasks crate). A view
 * takes no value of the wire, so the prefix is written here, once, and a
 * test holds it to Rust's.
 */
export const KEY_PREFIX = "task-";

const KEY = `${KEY_PREFIX}[0-9]+`;

const WHOLE = new RegExp(`^${KEY}$`);

/** Borders are ASCII: a key ends where a Cyrillic letter begins. */
const IN_TEXT = new RegExp(`(?<![A-Za-z0-9_-])${KEY}(?![A-Za-z0-9_-])`, "g");

export function isTaskKey(text: string): boolean {
  return WHOLE.test(text);
}

/** The key a person types a task by: `task-1050`, whatever the case, or its
 * number alone. Null for a text that is none. */
export function keyIn(text: string): string | null {
  const named = text.trim().toLowerCase();
  const key = named.startsWith(KEY_PREFIX) ? named : `${KEY_PREFIX}${named}`;
  return isTaskKey(key) ? key : null;
}

/** A key found in a text: its place, `from` up to `to`. */
export interface KeyInText {
  key: string;
  from: number;
  to: number;
}

/** The keys `text` names, in order. A word that is an address is one thing,
 * whatever it has inside. */
export function taskKeysIn(text: string): KeyInText[] {
  return [...text.matchAll(/\S+/g)]
    .filter(([word]) => !word.includes("://"))
    .flatMap((word) =>
      [...word[0].matchAll(IN_TEXT)].map((found) => {
        const from = word.index + found.index;
        return { key: found[0], from, to: from + found[0].length };
      }),
    );
}
