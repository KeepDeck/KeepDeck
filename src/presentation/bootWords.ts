/**
 * What the boot screen says when the app cannot be made — whatever failed:
 * the role catalog that could not be reached, or the making itself. It names
 * no cause of its own; the cause travels as data, and the log says more.
 */
export function bootRefusalWords(cause: string): string {
  return `KeepDeck could not start (${cause}). Quit and start it again — if it keeps happening, the log says more.`;
}
