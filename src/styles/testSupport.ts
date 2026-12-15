import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { Window } from "happy-dom";

/** Found from this file, not from the working directory: a test that reads
 *  the tree must not care where the runner was started. The module URL goes
 *  to `fileURLToPath` as a string — under happy-dom the global `URL` is the
 *  DOM's, and node refuses what it builds. */
export const STYLES_DIR = dirname(fileURLToPath(import.meta.url));

/**
 * CSS with its comments stripped. Some of these tests read the SOURCE rather
 * than the cascade — the cases no DOM can answer, like whether a rule inside a
 * container query still matches the shared rule it copies — and a comment can
 * hold anything a naive scan would trip over, braces included.
 */
export const stripComments = (css: string): string =>
  css.replace(/\/\*[\s\S]*?\*\//g, "");

/** One stylesheet, comments gone — the form the source readers below want. */
export const readStyles = (file: string): string =>
  stripComments(readFileSync(join(STYLES_DIR, file), "utf8"));

/**
 * The declarations of ONE flat rule, by selector, for the questions no DOM can
 * answer: happy-dom evaluates no `@container` at all, so a rule that lives
 * inside one is only reachable as text.
 *
 * The body pattern is deliberately `[^{}]*`: a rule that ever gains nesting
 * stops matching and the caller fails loudly, rather than a looser scan
 * quietly reading the wrong half of it. Values are read after `stripComments`,
 * and a declaration whose VALUE contains a brace (a generated `content`
 * string) would defeat that — so this refuses to guess, and callers pass
 * `from` to pick a copy inside a query over the base rule above it.
 */
export function ruleBody(
  css: string,
  selector: string,
  from = 0,
): Record<string, string> {
  const escaped = selector.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  const match = new RegExp(`(?:^|[}\\n])\\s*${escaped}\\s*\\{([^{}]*)\\}`).exec(
    css.slice(from),
  );
  if (!match) throw new Error(`no flat rule for ${selector}`);
  if (/["']/.test(match[1])) {
    throw new Error(
      `${selector} has a quoted value — this reader cannot tell a brace in a string from the end of a rule`,
    );
  }
  return Object.fromEntries(
    match[1]
      .split(";")
      .map((declaration) => declaration.trim())
      .filter(Boolean)
      .map((declaration) => {
        const colon = declaration.indexOf(":");
        return [
          declaration.slice(0, colon).trim(),
          declaration.slice(colon + 1).trim(),
        ];
      }),
  );
}

/** A declaration's leading number, e.g. `23px` or `min(180px, 44vw)` → 23/180. */
export function px(value: string): number {
  // A token stands for its value: sizes live in tokens.css now, and a
  // ladder that reads the source must read through them.
  const token = /^var\((--kd-[\w-]+)\)$/.exec(value.trim());
  if (token) {
    const declared = new RegExp(`${token[1]}:\\s*([^;]+);`).exec(readStyles("tokens.css"));
    if (!declared) throw new Error(`${token[1]} is not declared`);
    return px(declared[1]);
  }
  const match = /(\d+(?:\.\d+)?)px/.exec(value);
  if (!match) throw new Error(`no px length in "${value}"`);
  return Number(match[1]);
}

/**
 * The app's real stylesheet, assembled the way the app assembles it: every
 * sheet `index.css` imports, in import order, so a style test mounts what
 * ships rather than the one file it happens to be about. Source order is the
 * whole point — the cascade's tie-breaker is what several of these tests are
 * actually asserting.
 *
 * Shared because three test files needed it and a fourth would have copied
 * the import walk again; each caller still owns its own transform (happy-dom
 * drops some values and has to be handed them as custom properties) and its
 * own fixture.
 */
export const appCss = [
  ...readFileSync(join(STYLES_DIR, "index.css"), "utf8").matchAll(
    /@import\s+"([^"]+)"\s*;/g,
  ),
]
  .map((match) =>
    readFileSync(join(STYLES_DIR, match[1].replace(/^\.\//, "")), "utf8"),
  )
  .join("\n");

/** The page's own first paint (index.html's inline style), which the shipped
 *  sheets have to beat on the body — mounted after them, so only specificity
 *  can. */
export const pageCss = (() => {
  const inline = /<style>([\s\S]*?)<\/style>/.exec(readFileSync(join(STYLES_DIR, "..", "..", "index.html"), "utf8"));
  if (!inline) throw new Error("index.html has no inline style");
  return inline[1];
})();

/** The DOM's own word that a node is a document (`Node.DOCUMENT_NODE`). */
const DOCUMENT_NODE = 9;

/** Whether `node` is a document, by the DOM's own word — how happy-dom's
 *  document becomes the DOM's type: its typings leave out the legacy members
 *  lib.dom lists (`alinkColor`, `all`, `applets`…), so no cast reaches it. */
const isDocument = (node: { nodeType: number }): node is Document => node.nodeType === DOCUMENT_NODE;

/**
 * A document of its own under the app's styles — the shipped sheets, then
 * index.html's first paint, as the app stacks them (mountStage) — for a
 * reader of the cascade with no global DOM to read it in: the host harness
 * runs in node, and the chrome's probe reads the stage's numbers from what
 * ships.
 */
export function styledDocument(): Document {
  const { document } = new Window();
  for (const css of [appCss, pageCss]) {
    const sheet = document.createElement("style");
    sheet.textContent = css;
    document.head.append(sheet);
  }
  if (!isDocument(document)) throw new Error("happy-dom built no document");
  return document;
}

/** Whether a box paints no background — as happy-dom spells it: an unset
 *  colour reads "", a cleared one `none`. */
export const paintsNothing = (style: CSSStyleDeclaration): boolean =>
  ["", "none", "transparent"].includes(style.backgroundColor) &&
  ["", "none", "initial"].includes(style.backgroundImage);
