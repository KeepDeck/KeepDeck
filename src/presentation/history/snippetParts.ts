/** A run of a piece of a session's text: a match in it, or what stands
 * around one. */
export interface SnippetPart {
  text: string;
  hit: boolean;
}

/** What the session index puts before and after a match (`HIT_OPEN` and
 * `HIT_CLOSE` of its crate): no text a person reads has them, so brackets of
 * the text's own are text. */
const HIT_OPEN = "\u0002";
const HIT_CLOSE = "\u0003";

/** A piece of a session's text as the index marks it, in its parts. */
export function snippetParts(piece: string): SnippetPart[] {
  const parts = piece.split(HIT_OPEN).flatMap((chunk, at): SnippetPart[] => {
    if (at === 0) return [{ text: chunk, hit: false }];
    const [match = "", after = ""] = chunk.split(HIT_CLOSE);
    return [
      { text: match, hit: true },
      { text: after, hit: false },
    ];
  });
  return parts.filter((part) => part.text !== "");
}
