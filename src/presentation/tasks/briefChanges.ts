/**
 * What an edit of the brief changed, word by word over its plain text. A
 * brief is mostly rewritten, not corrected, and the words two sentences share
 * by chance would cut the picture into confetti: a few equal words between
 * two changes belong to the change.
 */
import { diffArrays } from "diff";

export interface Piece {
  kind: "same" | "added" | "removed";
  text: string;
}

/** Equal words between two changes that are too few to part them — on one
 * line: a line kept is a change's end, or a paragraph would run into the next. */
const JOINED_WORDS = 3;
/** Words kept of a long equal piece on each side that meets a change. */
const KEPT_WORDS = 12;
/** Past so many changed words the two are told as one text gone and another
 * come: the time grows with their square, and is about a third of a second
 * here. Of the longest briefs, two of long words with nothing in common are
 * still under it, two of short ones are past it. */
const MAX_EDITS = 2000;

/** By word, whatever the script: a word is not a run of Latin letters. */
const words = new Intl.Segmenter(undefined, { granularity: "word" });
const cut = (text: string) => Array.from(words.segment(text), ({ segment }) => segment);
const isWord = (token: string) => /[\p{L}\p{N}]/u.test(token);

const joins = (between: readonly string[]) => between.filter(isWord).length <= JOINED_WORDS && !between.some((token) => token.includes("\n"));

export function briefChanges(was: string, now: string): Piece[] {
  const parts = diffArrays(cut(was), cut(now), { maxEditLength: MAX_EDITS }) ?? [
    { value: [was], removed: true, added: false },
    { value: [now], removed: false, added: true },
  ];
  const pieces: Piece[] = [];
  let gone = "";
  let come = "";
  const endChange = () => {
    if (gone !== "") pieces.push({ kind: "removed", text: gone });
    if (come !== "") pieces.push({ kind: "added", text: come });
    gone = come = "";
  };
  parts.forEach(({ value, added, removed }, at) => {
    if (removed) gone += value.join("");
    else if (added) come += value.join("");
    else if (at > 0 && at < parts.length - 1 && joins(value)) {
      gone += value.join("");
      come += value.join("");
    } else {
      endChange();
      pieces.push({ kind: "same", text: shortened(value, { after: at > 0, before: at < parts.length - 1 }) });
    }
  });
  endChange();
  return pieces;
}

/** An equal piece with its middle left out: the words `after` the change that
 * ends before it, and those `before` the next one. */
function shortened(tokens: readonly string[], { after, before }: { after: boolean; before: boolean }): string {
  const at = tokens.flatMap((token, index) => (isWord(token) ? [index] : []));
  const kept = (after ? KEPT_WORDS : 0) + (before ? KEPT_WORDS : 0);
  // The dots stand for more than they take.
  if (at.length <= kept + KEPT_WORDS) return tokens.join("");
  const head = after ? tokens.slice(0, at[KEPT_WORDS - 1] + 1).join("") + " " : "";
  const tail = before ? " " + tokens.slice(at[at.length - KEPT_WORDS]).join("") : "";
  return `${head}…${tail}`;
}

/** `briefChanges`, worked out once for each version of one task's brief: its
 * text and the one after it never change. */
export function briefChangesOnce(): (brief: { v: number; was: string; now: string }) => Piece[] {
  const known = new Map<number, Piece[]>();
  return ({ v, was, now }) => {
    let pieces = known.get(v);
    if (pieces === undefined) known.set(v, (pieces = briefChanges(was, now)));
    return pieces;
  };
}
