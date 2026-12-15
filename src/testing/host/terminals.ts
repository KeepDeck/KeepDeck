// The window's terminal core as the page meets it: its claim, the facts it
// tells the page, what the window's display is told, and programs run in
// Pane sessions. A Pane session's output goes to the core and never to the
// page, so such a program says what it read through the one thing of it the
// page hears: its title — and, once a layout shows it, the text the display
// is shown.
import type { PaneSpawnSpec } from "../../app/ptyManager";
import type { SessionId } from "../../ipc/generated/lifecycle/SessionId";
import type { CssRect } from "../../ipc/generated/terminal/CssRect";
import type { Grid } from "../../ipc/generated/terminal/Grid";
import type { Layout } from "../../ipc/generated/terminal/Layout";
import type { Rgba } from "../../ipc/generated/terminal/Rgba";
import type { TerminalFact } from "../../ipc/generated/terminal/TerminalFact";
import type { TerminalTheme } from "../../ipc/generated/terminal/TerminalTheme";
import type { TextSize } from "../../ipc/generated/terminal/TextSize";
import type { ViewTerminal } from "../../ipc/generated/terminal/ViewTerminal";
import { claimTerminals as claim } from "../../ipc/terminal";
import { callsOf, type Host } from "./host";

const rgb = (r: number, g: number, b: number): Rgba => ({ r, g, b, a: 255 });

/** The colours a scenario's page claims the terminals in: a background no
 * default has, so an answer that names it names the claim's. */
export const hostTheme: TerminalTheme = {
  foreground: rgb(0xdd, 0xdd, 0xdd),
  background: rgb(0x12, 0x34, 0x56),
  cursor: rgb(0xff, 0xff, 0xff),
  selection: rgb(0x44, 0x44, 0x44),
  found: { r: 0xff, g: 0xfe, b: 0x3d, a: 0x59 },
  foundCurrent: { r: 0xee, g: 0x92, b: 0x3b, a: 0x8c },
  scrollbar: { r: 0xff, g: 0xff, b: 0xff, a: 0x59 },
  ansi: [
    rgb(0x00, 0x00, 0x00),
    rgb(0xcd, 0x00, 0x00),
    rgb(0x00, 0xcd, 0x00),
    rgb(0xcd, 0xcd, 0x00),
    rgb(0x00, 0x00, 0xee),
    rgb(0xcd, 0x00, 0xcd),
    rgb(0x00, 0xcd, 0xcd),
    rgb(0xe5, 0xe5, 0xe5),
    rgb(0x7f, 0x7f, 0x7f),
    rgb(0xff, 0x00, 0x00),
    rgb(0x00, 0xff, 0x00),
    rgb(0xff, 0xff, 0x00),
    rgb(0x5c, 0x5c, 0xff),
    rgb(0xff, 0x00, 0xff),
    rgb(0x00, 0xff, 0xff),
    rgb(0xff, 0xff, 0xff),
  ],
};

/** The text a scenario's page claims the terminals at. */
export const hostText: TextSize = { size: 13, lineHeight: 16 };

/** What the window's terminals told the page, from its claim on. */
export interface TerminalFacts {
  /** Every fact, in the order the core sent them. */
  heard: TerminalFact[];
  /** The titles `session`'s program set, in order. */
  titles(session: SessionId): string[];
}

/** Claim the window's terminals as a page life does — in `theme`'s colours,
 * its text at `text` — and hear what they tell the page from then on. A
 * Pane session opens only once they are claimed. */
export async function claimTerminals(theme: TerminalTheme = hostTheme, text: TextSize = hostText): Promise<TerminalFacts> {
  const heard: TerminalFact[] = [];
  const claimed = await claim(theme, text, (fact) => heard.push(fact));
  if (claimed.kind === "refused") throw new Error(`the core refused the claim: ${claimed.code}`);
  return {
    heard,
    titles: (session) => heard.flatMap((fact) => (fact.kind === "title" && fact.session === session ? [fact.title] : [])),
  };
}

/** A call the window's display was told, as the host says it on its pipe:
 * attached at a claim's text, a new page life, a layout placed — each view
 * it shows at its hole, and the part of it that shows when it is clipped,
 * and the blur over them when there is one — a view's Frame shown, as its
 * rows' text and the grid it is drawn at, its view's, a view let go with
 * its terminal, a view the page let go forgotten. The host's display
 * attaches at the first claim and says then that the page shows it
 * through, at scale 2, with a cell of 16 × 32 and overlay scrollers. */
export type Displayed =
  | { display: "attached"; text: TextSize }
  | { display: "connect" }
  | { display: "place"; epoch: number; shown: { view: number; rect: CssRect; clip?: CssRect }[]; blur?: number }
  | { display: "show"; view: number; text: string; grid: Grid }
  | { display: "release"; view: number }
  | { display: "forget"; view: number };

const DISPLAYED: Record<Displayed["display"], true> = { attached: true, connect: true, place: true, show: true, release: true, forget: true };

/** Whether a line the host said is a call the window's display was told. */
function isDisplayed(said: unknown): said is Displayed {
  if (typeof said !== "object" || said === null || !("display" in said)) return false;
  return typeof said.display === "string" && Object.prototype.hasOwnProperty.call(DISPLAYED, said.display);
}

/** What the window's display was told, from `mark` on the tape, in order. */
export function displayed(host: Pick<Host, "tape">, mark = 0): Displayed[] {
  return host.tape.slice(mark).flatMap(({ way, line }) => {
    if (way !== "← host" || !line.includes('"display"')) return [];
    const said: unknown = JSON.parse(line);
    return isDisplayed(said) ? [said] : [];
  });
}

/** One term_layout call as the page made it. */
export interface Laid {
  layout: Layout;
  terminals: ViewTerminal[];
}

function isLaid(call: unknown): call is Laid {
  return typeof call === "object" && call !== null && "layout" in call && "terminals" in call;
}

/** Every layout the page sent from `mark` on, in order. */
export const laid = (host: Pick<Host, "tape">, mark = 0): Laid[] => callsOf(host, "term_layout", mark).filter(isLaid);

/** What the page's channels heard from `mark` on the tape, in order. */
export function heardFrom(host: Pick<Host, "tape">, mark = 0): unknown[] {
  return host.tape.slice(mark).flatMap(({ way, line }) => {
    if (way !== "← host" || !line.startsWith('{"channel"')) return [];
    const said: unknown = JSON.parse(line);
    return typeof said === "object" && said !== null && "message" in said ? [said.message] : [];
  });
}

/** What every Pane program's script starts with: its terminal raw and
 * silent — each byte it is sent read as sent, none echoed — and three
 * words. `title` names its terminal (OSC 2). `upto HEX` reads its input up
 * to that byte, the byte included — an answer up to its final byte — and
 * says it in hex; `bytes N` reads N bytes and says them in hex. */
const PRELUDE = String.raw`stty raw -echo
title() { printf '\033]2;%s\007' "$1"; }
byte() { dd bs=1 count=1 2>/dev/null | od -An -tx1 | tr -d ' \n'; }
upto() { got=; while b=$(byte); [ -n "$b" ]; do got=$got$b; [ "$b" = "$1" ] && break; done; printf %s "$got"; }
bytes() { dd bs=1 count="$1" 2>/dev/null | od -An -tx1 | tr -d ' \n'; }
`;

/** `script` run by `sh` after the prelude, as a plain process in no folder,
 * in a Pane session: its output goes to the window's terminals. */
export function paneShell(script: string): PaneSpawnSpec {
  return { command: "/bin/sh", args: ["-c", `${PRELUDE}${script}`], cwd: null, cols: 80, rows: 24, mode: "pane" };
}

/** `text`'s bytes in hex, as `upto` and `bytes` say what they read. */
export function hex(text: string): string {
  return Array.from(new TextEncoder().encode(text), (byte) => byte.toString(16).padStart(2, "0")).join("");
}
