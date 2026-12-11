/**
 * What was entered in a pane — told by the pane's terminal in the window's
 * core, read by whoever needs to know that a HUMAN acted, or that words may
 * have gone into the pane's composer.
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
 * terminal's rule over the bytes it wrote; once text is written, an entry of
 * `text` — the person's (a paste, a drop, dictation, an input method's
 * commit) or what the deck writes (a task's delivery, mail's nudge, another
 * agent's `pane.write`, the voice plugin's dictation), which puts words in
 * the composer all the same. Only a person presses a key, so a key is the
 * signal the agent itself cannot forge.
 */
import type { Entry } from "../ipc/generated/terminal/Entry";

const listeners = new Set<(paneId: string, entry: Entry) => void>();

/** What was entered in this pane, as its terminal wrote it. */
export function reportPaneEntry(paneId: string, entry: Entry): void {
  for (const listener of [...listeners]) listener(paneId, entry);
}

/** Notify on everything entered, in any pane. */
export function subscribePaneEntries(listener: (paneId: string, entry: Entry) => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/**
 * Tell me whenever words may have gone into a pane's composer — any entry, a
 * person's key or anyone's text. Never the agent's own terminal traffic.
 */
export function subscribePaneComposerTouched(listener: (paneId: string) => void): () => void {
  return subscribePaneEntries((paneId) => listener(paneId));
}
