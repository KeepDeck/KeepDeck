/**
 * A text typed with the wrong keyboard layout on, read by the keys that were
 * pressed: Russian ЙЦУКЕН and US QWERTY, either way. For names the app itself
 * knows, never for what people write.
 */
const LATIN = "`qwertyuiop[]asdfghjkl;'zxcvbnm,.";
const RUSSIAN = "ёйцукенгшщзхъфывапролджэячсмитьбю";

const across = (from: string, to: string) => new Map([...from].map((letter, at) => [letter, to[at] ?? letter]));
const TO_LATIN = across(RUSSIAN, LATIN);
const TO_RUSSIAN = across(LATIN, RUSSIAN);

/** `text` by the other layout, in small letters, or null when it reads the
 * same there. One letter says too little to be read twice. */
export function otherLayout(text: string): string | null {
  const typed = text.toLowerCase();
  if (typed.trim().length < 2) return null;
  const letters = [...typed];
  const table = letters.some((letter) => TO_LATIN.has(letter)) ? TO_LATIN : TO_RUSSIAN;
  const read = letters.map((letter) => table.get(letter) ?? letter).join("");
  return read === typed ? null : read;
}
