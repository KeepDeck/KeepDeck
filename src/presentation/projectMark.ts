/**
 * The letters a project's mark says — ONE home, read by every surface that
 * shows a mark: the strip, its drag ghost, the Projects window.
 *
 * The person's own letters (`Project.mark`) are theirs and are never
 * changed. Every other project gets letters worked out from its name,
 * unique across the deck: three projects called KeepDeck, KeepDeck Web and
 * KeepDeck promo used to be three "KD" marks nobody could tell apart. One
 * pass, in deck order — whoever comes first keeps the plain initials — over
 * EVERY project, archived ones included, so restoring one never changes
 * the letters of the rest.
 */
import type { Project } from "../domain/deck";

/** A name's words, as letters: split at spaces, dots, dashes, underscores
 * and slashes, and where a lower case letter meets an upper one; a word
 * with no letter or digit in it (an emoji) is not a word here. Characters
 * are taken whole — never half of one. */
function wordsOf(name: string): string[][] {
  return name
    .replace(/([a-z0-9])([A-Z])/g, "$1 $2")
    .split(/[\s._\-/]+/)
    .map((word) => Array.from(word).filter((ch) => /[\p{L}\p{N}]/u.test(ch)))
    .filter((letters) => letters.length > 0);
}

/** The plain initials of a name: two words' first letters, else one word's
 * first two, case as typed ("web app" → "wa"); "?" for a name with none. */
export function projectInitials(name: string): string {
  return ladder(wordsOf(name))[0];
}

/** The letters a name may take, best first. The last rung, a digit after
 * the first letter, never runs out. */
function ladder(words: string[][]): string[] {
  const [first, second] = words;
  const last = words[words.length - 1];
  if (!first) return ["?"];
  const rungs =
    words.length >= 2
      ? [
          first[0] + second[0],
          first[0] + last[0],
          second.length > 1 ? first[0] + second[1] : null,
        ]
      : [
          first.slice(0, 2).join(""),
          first.length > 1 ? first[0] + first[first.length - 1] : null,
          first.length > 2 ? first[1] + first[first.length - 1] : null,
        ];
  return rungs.filter((rung): rung is string => rung !== null);
}

// The strip and window read the same immutable deck. A change to a pane
// creates another array, but only the ordered ids, names and manual marks
// can change the letters. Keep just those inputs across revisions.
type MarkInput = { id: string; name: string; mark: string | undefined };
const byDeck = new WeakMap<readonly Project[], ReadonlyMap<string, string>>();
let previous: { inputs: MarkInput[]; letters: ReadonlyMap<string, string> } | undefined;

export function projectMarks(projects: readonly Project[]): ReadonlyMap<string, string> {
  const cached = byDeck.get(projects);
  if (cached) return cached;
  if (!previous || !sameInputs(previous.inputs, projects)) {
    const next = projects.map(({ id, name, mark }) => ({ id, name, mark }));
    previous = { inputs: next, letters: assignMarks(next) };
  }
  byDeck.set(projects, previous.letters);
  return previous.letters;
}

function sameInputs(inputs: readonly MarkInput[], projects: readonly Project[]): boolean {
  return inputs.length === projects.length && projects.every(({ id, name, mark }, i) =>
    id === inputs[i].id && name === inputs[i].name && mark === inputs[i].mark
  );
}

/** Reserve the person's own marks first, then take the first available
 * rung in deck order, archived projects included. */
function assignMarks(projects: readonly MarkInput[]): ReadonlyMap<string, string> {
  const taken = new Set<string>();
  for (const { mark } of projects) if (mark !== undefined) taken.add(mark);
  const nextNumber = new Map<string, number>();
  const marks = new Map<string, string>();
  for (const project of projects) {
    if (project.mark !== undefined) {
      marks.set(project.id, project.mark);
      continue;
    }
    const rungs = ladder(wordsOf(project.name));
    let letters = rungs.find((rung) => !taken.has(rung));
    if (letters === undefined) {
      // Taken marks only accumulate during this pass. Earlier numbers
      // for this prefix are still occupied, even across different names.
      const prefix = Array.from(rungs[0])[0];
      let n = nextNumber.get(prefix) ?? 2;
      do {
        letters = `${prefix}${n++}`;
      } while (taken.has(letters));
      nextNumber.set(prefix, n);
    }
    taken.add(letters);
    marks.set(project.id, letters);
  }
  return marks;
}
