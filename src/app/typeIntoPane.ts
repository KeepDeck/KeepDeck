import type { AgentLifecycle } from "../domain/deck";
import { inputTerminal } from "../ipc/terminal";
import { livePaneSession } from "./ptyManager";

/** What goes into a pane: `text` as if typed by hand, inline and editable,
 * or `paste` as a bracketed paste, which agents' TUIs collapse into a
 * [Pasted …] placeholder; and whether Enter goes after it, as its own write
 * — a CR inside the text would be content, or a submit mid-text. */
export interface PaneText {
  kind: "text" | "paste";
  text: string;
  submit: boolean;
}

/** What became of it: the pane's terminal took it, or nothing was typed —
 * a prompt or a transition blocks input, the machine is taking the pane down, or no terminal is there to take it. */
export type PaneTook = "taken" | "blocked" | "leaving" | "noTerminal";

/** Types into a pane as the deck; `reach` is what the machine says of its
 * agent now. */
export async function typeIntoPane(paneId: string, reach: AgentLifecycle | null, input: PaneText): Promise<PaneTook> {
  if (reach?.kind === "closing") return "leaving";
  const session = livePaneSession(paneId);
  return session !== null && (await inputTerminal(session, { ...input, by: "deck" })) === "taken" ? "taken" : "noTerminal";
}
