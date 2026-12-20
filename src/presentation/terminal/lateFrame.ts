/** What a terminal's hole says while the frame it is to show is late — its
 * history is being read — and nothing while it is not. */
export function lateFrameWords(late: boolean): string | null {
  return late ? "Loading history…" : null;
}
