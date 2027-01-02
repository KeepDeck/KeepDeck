/**
 * Fuzzy name resolution — the bridge between what STT heard and the real
 * workspace/agent names. Deliberately conservative: a confident unique best
 * match or nothing; a tie or a weak match returns null and the command is
 * refused with the transcript shown, never executed against a guess.
 */
import { normalize } from "./grammar";
/** The grammar's own normalisation: the spoken fragment arrives through it,
 * so a candidate name must go through the same one or "O'Brien" never meets
 * the "obrien" the grammar hands over. */
const canon = normalize;

/** Spaces dropped entirely — "web site" and "Website" are the same thing. */
function packed(text: string): string {
  return canon(text).replace(/ /g, "");
}

function score(candidate: string, spoken: string): number {
  const c = canon(candidate);
  const s = canon(spoken);
  if (!c || !s) return 0;
  if (c === s || packed(candidate) === packed(spoken)) return 100;
  // Spoken references inflect and trail off ("кипдеке", "keepdeck workspace")
  // — a prefix either way is a strong signal.
  if (packed(candidate).startsWith(packed(spoken)) || packed(spoken).startsWith(packed(candidate)))
    return 80;
  if (packed(candidate).includes(packed(spoken)) || packed(spoken).includes(packed(candidate)))
    return 60;
  // Token overlap for multi-word names.
  const ct = new Set(c.split(" "));
  const st = s.split(" ");
  const hit = st.filter((t) => ct.has(t)).length;
  return hit > 0 ? Math.round((hit / Math.max(ct.size, st.length)) * 40) : 0;
}

/** Whether `spoken` is this very name, however it is spaced. */
export function isName(candidate: string, spoken: string): boolean {
  return packed(candidate) === packed(spoken);
}

/** Whether `spoken` says this name and nothing after it: the same letters
 * however they are spaced, or word for word with an ending added or dropped.
 * For a caller that must not take a name with other words trailing it. */
export function saysNameAlone(candidate: string, spoken: string): boolean {
  if (isName(candidate, spoken)) return true;
  const name = canon(candidate).split(" ");
  const said = canon(spoken).split(" ");
  return (
    name.length === said.length &&
    said.every((word, i) => word.startsWith(name[i]) || name[i].startsWith(word))
  );
}

const FLOOR = 40;

/** The unique best candidate for `spoken`, or null (unknown or ambiguous). */
export function bestMatch(candidates: string[], spoken: string): string | null {
  let best: string | null = null;
  let bestScore = 0;
  let tied = false;
  for (const candidate of candidates) {
    const s = score(candidate, spoken);
    if (s > bestScore) {
      best = candidate;
      bestScore = s;
      tied = false;
    } else if (s === bestScore && s > 0 && candidate !== best) {
      tied = true;
    }
  }
  if (bestScore < FLOOR || tied) return null;
  return best;
}
