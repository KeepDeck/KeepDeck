/** `items` as a sentence names them — `lead`, `lead or pm-1`, `lead, pm-1
 * and docs-2` — the one joiner for every sentence that names several: the
 * members a briefing or a refusal points at, the powers a role would hand
 * on, the agents a library reaches, the tabs a filter narrows. In the
 * domain, as the briefing's prose is built here and the words above it
 * read it too. */
export function listed(items: readonly string[], conjunction: "or" | "and"): string {
  return items.length <= 1 ? items.join("") : `${items.slice(0, -1).join(", ")} ${conjunction} ${items[items.length - 1]}`;
}
