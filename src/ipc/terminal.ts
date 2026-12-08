import { Channel, invoke } from "@tauri-apps/api/core";
import type { Layout } from "./generated/terminal/Layout";
import type { MarkerFormat } from "./generated/terminal/MarkerFormat";
import type { TerminalFact } from "./generated/terminal/TerminalFact";
import type { TerminalTheme } from "./generated/terminal/TerminalTheme";
import type { TextSize } from "./generated/terminal/TextSize";
import type { Unclaimed } from "./generated/terminal/Unclaimed";
import type { ViewTerminal } from "./generated/terminal/ViewTerminal";

/**
 * The window's terminal core as the page meets it: a page life's claim of
 * the window's terminals, and the layout of its terminal views. Their wire
 * types are generated from Rust (./generated/terminal).
 */

/** What a claim came to: the window's terminals are this page life's, its
 * epoch marker in the format answered — or the core's code why not. */
export type Claim = { kind: "claimed"; marker: MarkerFormat } | { kind: "refused"; code: Unclaimed };

const UNCLAIMED: Record<Unclaimed, true> = { noThread: true };

/** Whether a value thrown across IPC is the claim's coded refusal. */
function isUnclaimed(value: unknown): value is Unclaimed {
  return typeof value === "string" && Object.prototype.hasOwnProperty.call(UNCLAIMED, value);
}

/** This page life claims the window's terminals, in `theme`'s colours, its
 * text at `text`: what the terminals and the window's display tell the
 * page comes to `onFact` from now on, until a later page life claims them.
 * Once per page life, before its first layout. */
export async function claimTerminals(theme: TerminalTheme, text: TextSize, onFact: (fact: TerminalFact) => void): Promise<Claim> {
  const facts = new Channel<TerminalFact>();
  facts.onmessage = onFact;
  try {
    const marker = await invoke<MarkerFormat>("term_claim", { theme, text, facts });
    return { kind: "claimed", marker };
  } catch (thrown) {
    if (isUnclaimed(thrown)) return { kind: "refused", code: thrown };
    throw thrown;
  }
}

/** The page's layout of its terminal views at one epoch, and the terminal
 * and size in cells of each view it shows. The core answers nothing. */
export function layoutTerminals(layout: Layout, terminals: ViewTerminal[]): Promise<void> {
  return invoke("term_layout", { layout, terminals });
}
