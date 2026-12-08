/**
 * What a person entered in a pane — told by the pane's terminal in the
 * window's core, read by whoever needs to know that a HUMAN acted.
 *
 * Deliberately NOT the pane's write path. Traffic no person produced reaches
 * the agent too: the terminal answers the program's own queries on its
 * behalf — cursor position (`ESC[6n`), device attributes, synchronized-output
 * support, the background colour — and codex's TUI asks all four. Reading
 * intent off the byte stream therefore let an agent answer its own approval
 * prompt: the pane went from "Needs approval" to "Working" because it
 * repainted after a resize.
 *
 * So the terminal tells it from where it comes: once a person's key is
 * written, an entry of `key` — and whether it only moved around, the
 * terminal's rule over the bytes it wrote; once a person's text is written
 * (a paste, a drop, dictation, an input method's commit), an entry of
 * `text`. What the deck writes for them — a task's delivery, mail's nudge,
 * another agent's `pane.write` — tells nothing: that is the price of a
 * signal the agent itself cannot forge.
 */
import type { Entry } from "../ipc/generated/terminal/Entry";

const listeners = new Set<(paneId: string, entry: Entry) => void>();

/** What a person entered in this pane, as its terminal wrote it. */
export function reportPaneEntry(paneId: string, entry: Entry): void {
  for (const listener of [...listeners]) listener(paneId, entry);
}

/** Notify on everything a person enters, in any pane. */
export function subscribePaneEntries(listener: (paneId: string, entry: Entry) => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/**
 * Tell me whenever a person may have put words into a pane's composer — any
 * entry, a key or text. Never the agent's own terminal traffic, nor what the
 * deck wrote.
 */
export function subscribePaneComposerTouched(listener: (paneId: string) => void): () => void {
  return subscribePaneEntries((paneId) => listener(paneId));
}
