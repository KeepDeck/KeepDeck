import { tokenizeLines } from "./highlighter";
import type { LineTokens } from "./tokens";

// The engine, grammars and theme are fixed for the lifetime of this bundle.
// Key by both remaining inputs, without concatenating or hashing a group.
interface Entry {
  text: string;
  lang: string;
  result: Promise<LineTokens[] | null>;
  readers: number;
  controller: AbortController;
}

const languages = new Map<string, Map<string, Entry>>();
const idle = new Set<Entry>();
let readers = 0;
let idleUnits = 0;

// Bound surplus storage independently of active readers. Aligned runs are
// non-empty and lines are LF-delimited, so each code unit pays for at most
// one token or line as well as its source. Include the language and a base
// charge for small entries. No traversal of worker output on the UI thread.
const MAX_IDLE_UNITS = 256 * 1024;
function weight(entry: Entry): number {
  return 4096 + entry.text.length + entry.lang.length;
}

function forget(entry: Entry): void {
  const versions = languages.get(entry.lang);
  if (versions?.get(entry.text) !== entry) return;
  versions.delete(entry.text);
  if (versions.size === 0) languages.delete(entry.lang);
  if (idle.delete(entry)) idleUnits -= weight(entry);
}

function release(entry: Entry): void {
  readers--;
  entry.readers--;
  if (entry.readers === 0 && languages.get(entry.lang)?.get(entry.text) === entry) {
    // Already dispatched work can finish. Only queued jobs listen for abort.
    entry.controller.abort();
    const units = weight(entry);
    if (units > MAX_IDLE_UNITS) forget(entry);
    else {
      idle.add(entry);
      idleUnits += units;
    }
  }
  for (const oldest of idle) {
    if (readers > 0 && idleUnits <= MAX_IDLE_UNITS) break;
    forget(oldest);
  }
}

/** Share both pending and completed work. Release after React has attached
 * the replacement group, so even an oversized side survives a sibling edit. */
export function acquireHighlight(text: string, lang: string) {
  let versions = languages.get(lang);
  if (!versions) {
    versions = new Map();
    languages.set(lang, versions);
  }
  let entry = versions.get(text);
  if (!entry) {
    const controller = new AbortController();
    const result = tokenizeLines(text, lang, controller.signal);
    entry = { text, lang, result, readers: 0, controller };
    versions.set(text, entry);
    const created = entry;
    created.result.then(
      (lines) => { if (!lines) forget(created); },
      () => forget(created),
    );
  }
  if (idle.delete(entry)) idleUnits -= weight(entry);
  entry.readers++;
  readers++;
  const held = entry;
  return { result: held.result, release: () => queueMicrotask(() => release(held)) };
}
