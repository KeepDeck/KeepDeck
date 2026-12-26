/** A name as an artifact's id may be written: its borders are ASCII, the
 * same as a task key's (`taskKeysIn`). */
const NAME = /[A-Za-z0-9_-]+/g;

/**
 * Those of `published` that `text` names by their ids, in the order it does,
 * each once. An id of one word may be an ordinary word ("limits"), so it
 * counts in backquotes alone. A word that is an address is one thing,
 * whatever it has inside.
 */
export function artifactsNamedIn<T extends { id: string }>(text: string, published: readonly T[]): T[] {
  const byId = new Map(published.map((artifact) => [artifact.id, artifact] as const));
  const named = new Set<T>();
  for (const [word] of text.matchAll(/\S+/g)) {
    if (word.includes("://")) continue;
    for (const found of word.matchAll(NAME)) {
      const id = found[0];
      const artifact = byId.get(id);
      if (artifact === undefined) continue;
      const quoted = word[found.index - 1] === "`" && word[found.index + id.length] === "`";
      if (id.includes("-") || quoted) named.add(artifact);
    }
  }
  return [...named];
}
