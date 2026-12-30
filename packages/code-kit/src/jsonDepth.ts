// Shiki's JSON rule stack gets more expensive at each level. Check inside
// the worker before loading the grammar so a deep file yields the queue.
const MAX_JSON_DEPTH = 128;

/** Both bundled JSON grammars recognize comments. Count open containers
 * across lines, ignoring delimiters inside strings and comments. Keep the
 * expected closers so a stray '}' cannot hide an open array during edits. */
export function exceedsJsonDepth(text: string): boolean {
  const closers: string[] = [];
  let quoted = false;
  for (let i = 0; i < text.length; i++) {
    const ch = text[i];
    if (quoted) {
      if (ch === "\\") i++;
      else if (ch === '"') quoted = false;
    } else if (ch === '"') {
      quoted = true;
    } else if (ch === "/" && text[i + 1] === "/") {
      i = text.indexOf("\n", i + 2);
      if (i === -1) return false;
    } else if (ch === "/" && text[i + 1] === "*") {
      const end = text.indexOf("*/", i + 2);
      if (end === -1) return false;
      i = end + 1;
    } else if (ch === "[" || ch === "{") {
      if (closers.length === MAX_JSON_DEPTH) return true;
      closers.push(ch === "[" ? "]" : "}");
    } else if (ch === closers[closers.length - 1]) {
      closers.pop();
    }
  }
  return false;
}
