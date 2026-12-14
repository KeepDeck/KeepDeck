/**
 * The stage's CSS as a browser resolves it, for the tests of what the grid
 * lays: the test DOM keeps the grid's custom properties but drops a side
 * written as a `calc()` over them, so a test reads the sides itself.
 *
 * A value is a `calc()` of lengths and numbers — px, a percentage of the
 * box's size, a `var()` of another of the grid's properties — added, taken
 * away and scaled as CSS allows them: `+` and `-` between two lengths, a
 * space on each side, `*` with a number on one side. Anything else is not
 * CSS the browser would read there, and throws.
 */

/** A length, in px, or a number. */
type Value = { kind: "length"; px: number } | { kind: "number"; n: number };

/** A token of a value: a space, `calc(`, a `var()`, a bracket, `*`, a `+`
 * or `-` with a space after it, or a number with its unit. */
const TOKEN = /\s+|calc\(|var\(--[\w-]+\)|[()*]|[+-](?=\s)|[+-]?(?:\d+\.?\d*|\.\d+)(?:e[+-]?\d+)?(?:px|%)?/iy;

/** The tokens of `css` but its spaces — throwing at one CSS would not read,
 * or at a `+` or `-` with no space before it. */
function tokensOf(css: string): string[] {
  const tokens: string[] = [];
  TOKEN.lastIndex = 0;
  while (TOKEN.lastIndex < css.length) {
    const at = TOKEN.lastIndex;
    const token = TOKEN.exec(css)?.[0];
    if (token === undefined) throw new Error(`not CSS a browser reads, at ${String(at)}: ${css}`);
    if (token.trim() === "") continue;
    if ((token === "+" || token === "-") && !/\s/.test(css.charAt(at - 1))) throw new Error(`a ${token} with no space before it: ${css}`);
    tokens.push(token);
  }
  return tokens;
}

const NUMBER = /^([+-]?(?:\d+\.?\d*|\.\d+)(?:e[+-]?\d+)?)(px|%)?$/i;

/**
 * The px `css` stands at in a box `size` px long along its axis, each
 * `var()` read off `property` — a custom property of the grid's box — as a
 * value of its own.
 */
export function cssPx(css: string, property: (name: string) => string | undefined, size: number): number {
  const tokens = tokensOf(css);
  let at = 0;
  const fail = (why: string): never => {
    throw new Error(`${why} at token ${String(at)}: ${css}`);
  };
  const sum = (): Value => {
    let value = product();
    while (tokens[at] === "+" || tokens[at] === "-") {
      const sign = tokens[at] === "+" ? 1 : -1;
      at += 1;
      const term = product();
      if (value.kind !== "length" || term.kind !== "length") return fail("a sum of other than two lengths");
      value = { kind: "length", px: value.px + sign * term.px };
    }
    return value;
  };
  const product = (): Value => {
    let value = factor();
    while (tokens[at] === "*") {
      at += 1;
      const by = factor();
      if (value.kind === "number") value = by.kind === "number" ? { kind: "number", n: value.n * by.n } : { kind: "length", px: value.n * by.px };
      else if (by.kind === "number") value = { kind: "length", px: value.px * by.n };
      else return fail("a length times a length");
    }
    return value;
  };
  const factor = (): Value => {
    const token = tokens[at];
    at += 1;
    if (token === "calc(" || token === "(") {
      const value = sum();
      if (tokens[at] !== ")") return fail("no closing bracket");
      at += 1;
      return value;
    }
    const name = token === undefined ? null : /^var\((--[\w-]+)\)$/.exec(token);
    if (name !== null) {
      const value = property(name[1]);
      return value === undefined ? fail(`no ${name[1]}`) : { kind: "length", px: cssPx(value, property, size) };
    }
    const number = token === undefined ? null : NUMBER.exec(token);
    if (number === null) return fail("no value");
    const n = Number(number[1]);
    if (number[2] === undefined) return { kind: "number", n };
    return { kind: "length", px: number[2] === "%" ? (n / 100) * size : n };
  };
  const value = sum();
  if (at !== tokens.length) fail("more after the value");
  return value.kind === "length" ? value.px : fail("a number, not a length");
}
