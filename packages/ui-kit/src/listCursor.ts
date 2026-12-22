/**
 * How the keyboard walks a vertical list — a menu's items, a picker's
 * options, the suggestions under a field: one rule for the step, and one
 * for the letters typed to find an option.
 */

/** Where a key moves the cursor in a list of `count` from `at` (-1: none
 * yet): Down and Up step, wrapping; Home and End go to the ends. Null for
 * any other key. A refused item is still reached — its reason is read
 * there. */
export function listStep(key: string, at: number, count: number): number | null {
  if (count === 0) return null;
  switch (key) {
    case "ArrowDown":
      return at < 0 ? 0 : (at + 1) % count;
    case "ArrowUp":
      return at < 0 ? count - 1 : (at - 1 + count) % count;
    case "Home":
      return 0;
    case "End":
      return count - 1;
    default:
      return null;
  }
}

/** Letters typed further apart than this start a new search. */
const TYPED_PAUSE_MS = 500;

/** The letters typed so far: as typed, as their keys spell on a Latin
 * layout, and when the last came. */
export interface Typed {
  text: string;
  latin: string;
  at: number;
}

/**
 * What a typed character finds in a list of `options`, the cursor on `from`
 * (-1: none): the letters so far, and the option that starts with them — null
 * for none. Letters typed one after another add up; the same letter again
 * steps through the options that start with it. The letters as typed come
 * first, then as the keys spell on a Latin layout: "в" finds "Done", and a
 * Russian name is found by its own letters. Null for a key that is no
 * character, and for Space, which picks.
 */
export function typeAhead(
  options: readonly string[],
  from: number,
  typed: Typed | null,
  key: { key: string; code: string },
  now: number,
): { typed: Typed; to: number | null } | null {
  if (key.key.length !== 1 || key.key === " ") return null;
  const char = key.key.toLowerCase();
  const latinChar = /^Key[A-Z]$/.test(key.code) ? key.code.slice(3).toLowerCase() : char;
  const going = typed !== null && now - typed.at < TYPED_PAUSE_MS ? typed : null;
  const next: Typed = { text: (going?.text ?? "") + char, latin: (going?.latin ?? "") + latinChar, at: now };
  const names = options.map((option) => option.trim().toLowerCase());
  /** The first option from `start` on, round the end, that begins so. */
  const find = (prefix: string, start: number): number | null => {
    for (let i = 0; i < names.length; i++) {
      const at = (start + i) % names.length;
      if (names[at].startsWith(prefix)) return at;
    }
    return null;
  };
  // A letter more may still mean the option the cursor is on; a first
  // letter, or the same one again, means the next.
  const here = Math.max(from, 0);
  const search = (letters: string, letter: string): number | null => {
    if (letters.length > 1) {
      const found = find(letters, here);
      if (found !== null || letters !== letter.repeat(letters.length)) return found;
    }
    return find(letter, from + 1);
  };
  return { typed: next, to: search(next.text, char) ?? search(next.latin, latinChar) };
}
