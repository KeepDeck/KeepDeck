/**
 * Legacy: the input an xterm view of a pane registers — raw bytes (`write`)
 * and xterm's own paste (`paste`). The deck no longer writes through it: an
 * agent's pane is a Pane session, and everything that reaches its program —
 * a person's keys and text, a task's delivery, mail's nudge, `pane.write`,
 * a drop — goes to its terminal in the window's core (`term_input`), which
 * frames, orders and, for the deck, holds it until the program reads. Only
 * `TerminalPane`, which nothing mounts any more, still registers here, until
 * xterm goes with it.
 */

export interface PaneInput {
  write: (text: string) => void;
  paste?: (text: string) => void;
}

const entries = new Map<string, PaneInput>();

/** Register a pane's input (both channels); returns an unregister fn for
 * cleanup. */
export function registerPaneInput(id: string, input: PaneInput): () => void {
  entries.set(id, input);
  return () => {
    // Only delete if it's still ours — guards against a re-mount that already
    // replaced the entry (e.g. a StrictMode double-mount).
    if (entries.get(id) === input) entries.delete(id);
  };
}
