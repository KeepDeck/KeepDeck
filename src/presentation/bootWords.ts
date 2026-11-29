/**
 * What the boot screen says when the app cannot be made: the one case is a
 * role catalog that could not be reached at all, which every reader of
 * roles needs. The cause travels as data; the log says more.
 */
export function bootRefusalWords(cause: string): string {
  return `KeepDeck could not start: its role catalog could not be reached (${cause}). Quit and start it again — if it keeps happening, the log says more.`;
}
