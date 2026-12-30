/** Bound parser input and the number of style ranges a document can retain.
 * Generated, minified or oversized text stays readable without colors. */
export const MAX_HIGHLIGHT_CHARS = 512 * 1024;

/** One line this long means generated/minified content — grammar state on such
 * a line costs seconds, and nobody reads minified code by color. */
export const MAX_HIGHLIGHT_LINE_CHARS = 4000;

/** Whether `text` is sane to tokenize. All-or-nothing on purpose: a partial
 * highlight (some lines colored, some not) reads as a rendering bug. */
export function canHighlight(text: string): boolean {
  if (text.length > MAX_HIGHLIGHT_CHARS) return false;
  let start = 0;
  while (start <= text.length) {
    const end = text.indexOf("\n", start);
    const lineEnd = end === -1 ? text.length : end;
    if (lineEnd - start > MAX_HIGHLIGHT_LINE_CHARS) return false;
    if (end === -1) break;
    start = end + 1;
  }
  return true;
}
