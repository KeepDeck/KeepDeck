import { Channel, invoke } from "@tauri-apps/api/core";
import type { SessionId } from "./generated/lifecycle/SessionId";
import type { Copied } from "./generated/terminal/Copied";
import type { Cleanup } from "./generated/terminal/Cleanup";
import type { CssPoint } from "./generated/terminal/CssPoint";
import type { HistoryCleanup } from "./generated/terminal/HistoryCleanup";
import type { HistoryStorage } from "./generated/terminal/HistoryStorage";
import type { Input } from "./generated/terminal/Input";
import type { Layout } from "./generated/terminal/Layout";
import type { Link } from "./generated/terminal/Link";
import type { MarkerFormat } from "./generated/terminal/MarkerFormat";
import type { Search } from "./generated/terminal/Search";
import type { Select } from "./generated/terminal/Select";
import type { TerminalFact } from "./generated/terminal/TerminalFact";
import type { TerminalTheme } from "./generated/terminal/TerminalTheme";
import type { TextSize } from "./generated/terminal/TextSize";
import type { Took } from "./generated/terminal/Took";
import type { Unclaimed } from "./generated/terminal/Unclaimed";
import type { ViewId } from "./generated/terminal/ViewId";
import type { ViewTerminal } from "./generated/terminal/ViewTerminal";

/**
 * The window's terminal core as the page meets it: a page life's claim of
 * the window's terminals, the layout of its terminal views, the input to a
 * terminal, a view's selection and its search, the copy of its buffer or
 * of a view's selection, the link under a point of a view, the wheel's
 * claim of the window's scroll gesture, the history's limit and what its
 * files take on the disk. Their wire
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
 * of each view it shows — with its hole's form, for a tile's view: the
 * views count their cells themselves. The core answers nothing. */
export function layoutTerminals(layout: Layout, terminals: ViewTerminal[]): Promise<void> {
  return invoke("term_layout", { layout, terminals });
}

/** `input` for `session`'s terminal — a key, text, a paste, a composition,
 * the focus, dropped paths, a paste of the pasteboard, the pointer over a
 * view — in the order sent: answers whether the session has a terminal to
 * take it. */
export function inputTerminal(session: SessionId, input: Input): Promise<Took> {
  return invoke<Took>("term_input", { session, input });
}

/** `session`'s whole shown buffer — its history and its screen — or, with
 * a `view`, that view's selection, put on the clipboard: answers what its
 * terminal handed there. */
export function copyTerminal(session: SessionId, view: ViewId | null = null): Promise<Copied> {
  return invoke<Copied>("term_copy", { session, view });
}

/** `select` in `view` of `session`'s terminal, in the order of its input:
 * answers whether the session has a terminal to take it. */
export function selectTerminal(session: SessionId, view: ViewId, select: Select): Promise<Took> {
  return invoke<Took>("term_select", { session, view, select });
}

/** `search` in `view` of `session`'s terminal, in the order of its input —
 * a Find per edit of the query keeps its order: answers whether the
 * session has a terminal to take it. What the search finds comes back as
 * the view's facts. */
export function searchTerminal(session: SessionId, view: ViewId, search: Search): Promise<Took> {
  return invoke<Took>("term_search", { session, view, search });
}

/** The link a click at `point` (CSS px from the view's top-left) of `view`
 * of `session`'s terminal opens: none when nothing is there. */
export function terminalLink(session: SessionId, view: ViewId, point: CssPoint): Promise<Link | null> {
  return invoke<Link | null>("term_link", { session, view, point });
}

/** The page claims the window's scroll gesture for `view`, the pointer at
 * `point` over it: the wheel turns it from now on. */
export function claimTerminalWheel(view: ViewId, point: CssPoint): Promise<void> {
  return invoke("term_wheel", { view, point });
}

/** How many rows of history every terminal keeps: the page's setting. */
export function setTerminalHistory(rows: number): Promise<void> {
  return invoke("term_history_limit", { rows });
}

/** What the history on the disk takes: its directory still prepared,
 * unavailable, or ready with the files of every session generation and
 * their sum — `pending` is part of `bytes`, `allocated` is null while any
 * file's room is unknown. Answered at once from the last published counts. */
export function terminalHistoryUsage(): Promise<HistoryStorage> {
  return invoke<HistoryStorage>("term_history_usage");
}

/** Cleans the history of every terminal up as `cleanup` says — `clear` drops
 * the oldest history on the disk, `retry` only tries the files whose removal
 * failed again — and answers each terminal's answer, whether one left old
 * records behind history in memory alone (`clear` only), and what remains on
 * the disk, or `null` when that is unknown. `unavailable` when there were no
 * terminals to ask. */
export function cleanTerminalHistory(cleanup: Cleanup): Promise<HistoryCleanup> {
  return invoke<HistoryCleanup>("term_clean_history", { cleanup });
}
