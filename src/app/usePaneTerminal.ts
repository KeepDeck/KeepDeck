import { registerPaneInput, type PaneInput } from "./paneInput";
import { reportPaneEntry } from "./paneKeys";
import { attachPane, isPaneLaunched, resizePane, writePane, type PaneSink } from "./ptyManager";

/**
 * What a terminal view needs of its pane: the PTY it shows (attach, write,
 * resize), whether that PTY is up yet, and the two lanes it feeds back —
 * the input a voice or task delivery writes through, and the keys a person
 * types (the answer lane).
 */
export interface PaneTerminalPort {
  isLaunched(paneId: string): boolean;
  /** Stream the pane's output into `sink` until the returned detach. */
  attach(paneId: string, sink: PaneSink): () => void;
  write(paneId: string, data: string): void;
  resize(paneId: string, cols: number, rows: number): void;
  /** Make `input` the pane's delivery channel until the returned disposer. */
  registerInput(paneId: string, input: PaneInput): () => void;
  reportKey(paneId: string, key: string): void;
  /** Text a person put into this pane by a way that is not a key press — a
   * paste (⌘V, the Edit menu), the system's dictation, an input method.
   * Words in the composer all the same, and a line typed after them would be
   * sent with them. */
  reportTextInput(paneId: string): void;
}

const port: PaneTerminalPort = {
  isLaunched: (paneId) => isPaneLaunched(paneId),
  attach: (paneId, sink) => attachPane(paneId, sink),
  write: (paneId, data) => writePane(paneId, data),
  resize: (paneId, cols, rows) => resizePane(paneId, cols, rows),
  registerInput: (paneId, input) => registerPaneInput(paneId, input),
  // Which written key only moved around is the core's rule, over the bytes
  // it writes; a view xterm draws (none is mounted since the panes moved to
  // the core) tells every key as one that did not.
  reportKey: (paneId) => reportPaneEntry(paneId, { kind: "key", navigation: false }),
  reportTextInput: (paneId) => reportPaneEntry(paneId, { kind: "text" }),
};

/** The pane terminal port. Stable across renders. */
export function usePaneTerminal(): PaneTerminalPort {
  return port;
}

export type { PaneInput, PaneSink };
