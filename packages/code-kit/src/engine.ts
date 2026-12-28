/**
 * The kit's parsers run in the highlight worker (worker.ts): compiling a grammar is a
 * single synchronous task of up to ~650 ms (cpp), and no amount of scheduling
 * on the main thread keeps that from freezing the UI. highlighter.ts is the
 * main-thread client.
 *
 * Every grammar (grammars.ts) and the theme are imported STATICALLY, and the
 * Oniguruma WASM comes inlined: the worker is itself inlined into the
 * plugin's one ESM file (the host loads exactly one file per plugin), so
 * nothing here may be a separate asset or chunk. The weight lands in each
 * consuming plugin's bundle by design.
 *
 * Oniguruma, not the JS regex engine: it is the engine the grammars are
 * written for, and in the webview's JavaScriptCore the JS engine's cold
 * compile of a single line runs ~370 ms against Oniguruma's ~25 ms.
 *
 * No per-line time limit (`tokenizeTimeLimit: 0`). Shiki's default 500 ms
 * stops a line mid-scan and carries the rule stack it stopped in into the next
 * line — stopped just after a comment's opener, everything after reads as
 * comment until the next closer. Off the main thread a slow line costs only
 * time; limits.ts already keeps pathological input (huge files, minified
 * lines) from reaching the engine at all.
 *
 * Lezer has its own static tables. Only other languages need a Shiki instance.
 */
import {
  createHighlighterCore,
  type HighlighterCore,
} from "@shikijs/core";
import { createOnigurumaEngine } from "@shikijs/engine-oniguruma";
import getWasmInstance from "@shikijs/engine-oniguruma/wasm-inlined";
import themeOneDarkPro from "@shikijs/themes/one-dark-pro";
import { GRAMMARS } from "./grammars";
import { exceedsJsonDepth } from "./jsonDepth";
import { lezerFor } from "./lezer";
import { packThemed, type PackedLines } from "./packed";

/** How every call tokenizes: the one theme, and no time limit (see above). */
const TOKENIZE = { theme: "one-dark-pro", tokenizeTimeLimit: 0 };

let instance: Promise<HighlighterCore> | null = null;

/** The instance, created on first use. A creation that fails is forgotten,
 * so the next request tries again instead of every one in the session
 * failing on the same cached rejection. */
function getHighlighter(): Promise<HighlighterCore> {
  instance ??= createHighlighterCore({
    langs: GRAMMARS,
    themes: [themeOneDarkPro],
    engine: createOnigurumaEngine(getWasmInstance),
  }).catch((cause: unknown) => {
    instance = null;
    throw cause;
  });
  return instance;
}

/**
 * Tokenize `text` into packed ranges in the original UTF-16 source
 * (see packed.ts for the alignment guarantees). `lang` may be a canonical id
 * (what `langFor` emits) or any grammar alias — "bash", "ts", "py" — which is
 * what a Markdown fence names. Unsupported languages and excessively nested
 * JSON return null for plain display. Engine failures reject.
 */
export async function tokenize(
  text: string,
  lang: string,
): Promise<PackedLines | null> {
  if ((lang === "json" || lang === "jsonc") && exceedsJsonDepth(text)) return null;
  const lezer = lezerFor(lang);
  if (lezer) return lezer(text);
  const highlighter = await getHighlighter();
  if (!isLoaded(highlighter, lang)) return null;
  const { tokens } = highlighter.codeToTokens(text, { lang, ...TOKENIZE });
  return packThemed(text, tokens);
}

/** What a warm-up tokenizes. A grammar compiles its rules as the text first
 * reaches them, so a lone character pays only the root's share (cpp: ~300 of
 * ~650 ms): this mixes the constructs most grammars branch on — keywords,
 * calls, blocks, strings, numbers, both comment styles — in no one language's
 * syntax. */
const WARM_SAMPLE =
  'import x from "y";\n#include <z>\nfun main(a: int) { return f("s", 1.5) } // c\n/* b */ def g(): pass\n';

/** Starting the worker already loads the Lezer tables. Defer the WASM
 * instance until a request names a language that might need Shiki. */
export async function warm(lang: string | null): Promise<void> {
  if (lang === null || lezerFor(lang)) return;
  const highlighter = await getHighlighter();
  if (!isLoaded(highlighter, lang)) return;
  highlighter.codeToTokens(WARM_SAMPLE, { lang, ...TOKENIZE });
}

/** Whether `lang` resolves to a loaded grammar. `getLanguage` follows the
 * grammars' own alias table (`getLoadedLanguages` lists only canonical ids,
 * which would wrongly reject "bash" or "ts") and throws on a miss — the one
 * probe that treats ids and aliases uniformly. */
function isLoaded(highlighter: HighlighterCore, lang: string): boolean {
  try {
    highlighter.getLanguage(lang);
    return true;
  } catch {
    return false;
  }
}
