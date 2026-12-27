// @vitest-environment happy-dom
import { invoke } from "@tauri-apps/api/core";
import { TERMINAL_THEME } from "@keepdeck/terminal-kit";
import { afterEach, describe, expect, it } from "vitest";
import type { SessionId } from "../../ipc/generated/lifecycle/SessionId";
import type { Copied } from "../../ipc/generated/terminal/Copied";
import type { Findings } from "../../ipc/generated/terminal/Findings";
import type { Input } from "../../ipc/generated/terminal/Input";
import type { Layout } from "../../ipc/generated/terminal/Layout";
import type { Press } from "../../ipc/generated/terminal/Press";
import type { Search } from "../../ipc/generated/terminal/Search";
import type { TerminalFact } from "../../ipc/generated/terminal/TerminalFact";
import type { ViewTerminal } from "../../ipc/generated/terminal/ViewTerminal";
import { openSession, type SessionEvent } from "../../ipc/session";
import { inputTerminal, searchTerminal } from "../../ipc/terminal";
import { terminalTheme } from "../../presentation/terminal/terminalTheme";
import { startDeck, type Deck } from "./deck";
import { callsOf, useHost } from "./host";
import { displayed, hex, paneShell } from "./terminals";

/**
 * The window's terminal core through its doors, on the app itself, with no
 * display: a page claims the terminals, a Pane session's program runs in
 * one, and the page hears of it only its exit and the facts the core sends
 * — here its title, by which each program says what it read. No view is
 * laid out unless a scenario lays one out: the core parses, answers and
 * reports for a terminal nobody shows.
 */
describe("the window's terminal core, through its doors", () => {
  const host = useHost();
  let deck: Deck | null = null;

  afterEach(() => {
    deck?.dispose();
    deck = null;
  });

  const until = (label: string, ok: () => boolean) => host().until(label, ok, 15_000);

  /** A page whose runtime claimed the window's terminals at its start — and
   * did `claimed` once its claim was in — and `script` running in a Pane
   * session it opened: the titles its program set, what its session's
   * channel told the page, and every fact the terminals told it. */
  async function program(script: string, claimed: () => Promise<unknown> = async () => {}) {
    const d = (deck = await startDeck(host()));
    await d.workspaceUp();
    const heard: TerminalFact[] = [];
    d.runtime.terminals.subscribe((fact) => heard.push(fact));
    await d.runtime.terminals.claimed();
    // The history's limit the page's setting asks for goes once the claim is
    // in: what a scenario sets comes after it.
    await until("the page's history limit was sent", () => callsOf(host(), "term_history_limit").length > 0);
    await claimed();
    const launch = await d.leaseLaunch();
    const events: SessionEvent[] = [];
    const session = await openSession(paneShell(script), launch.permit, launch.owner, (event) => events.push(event));
    const titles = () => heard.flatMap((fact) => (fact.kind === "title" && fact.session === session.id ? [fact.title] : []));
    return { session: session.id, events, heard, titles, titled: (prefix: string) => titles().some((title) => title.startsWith(prefix)) };
  }

  /** A paste for `session`'s program, as the page's input door sends it. */
  const paste = (session: SessionId, text: string, submit = false) => invoke("term_input", { session, input: { kind: "paste", text, submit, by: "person" } satisfies Input });

  /** A key pressed in view 1, nothing held but what `held` says. */
  const press = (key: Press["key"], held: Partial<Press> = {}): Input => ({ kind: "key", view: 1, press: { key, shift: false, alt: false, ctrl: false, meta: false, ...held } });

  it("answers DA1, CPR and OSC 11 for a terminal no view shows, from its screen and the claimed theme", async () => {
    const p = await program(String.raw`printf '\033[c'; title "da1 $(upto 63)"
printf '\033[6n'; title "cpr $(upto 52)"
printf '\033]11;?\033\\'; title "osc11 $(upto 5c)"`);
    await until("all three answered", () => p.titled("osc11 "));
    const { r, g, b } = terminalTheme(TERMINAL_THEME).background;
    const channel = (value: number) => value.toString(16).padStart(2, "0").repeat(2);
    expect(p.titles()).toEqual([`da1 ${hex("\x1b[?1;2c")}`, `cpr ${hex("\x1b[1;1R")}`, `osc11 ${hex(`\x1b]11;rgb:${channel(r)}/${channel(g)}/${channel(b)}\x1b\\`)}`]);
    expect(callsOf(host(), "term_layout")).toEqual([]);
  });

  it("tells the page the title of a terminal no view shows, and none of its output", async () => {
    const p = await program(String.raw`title 'a hidden pane'; printf 'some output\r\n'`);
    // The terminal feeder reports titles on a separate channel from the session's exit.
    await until("both the title and the exit arrived", () => p.titles().length > 0 && p.events.some((event) => event.type === "exit"));
    expect(p.titles()).toEqual(["a hidden pane"]);
    expect(p.events).toEqual([{ type: "exit", success: true, code: 0 }]);
    expect(callsOf(host(), "term_layout")).toEqual([]);
  });

  it("brackets a paste only while the program asks for it", async () => {
    // It waits for a byte between its titles: of the titles one piece of
    // its output sets, the core tells only the last.
    const p = await program(String.raw`title ready-plain; title "plain $(bytes 3)"
bytes 1 >/dev/null; printf '\033[?2004h'; title ready-bracketed; title "bracketed $(bytes 15)"`);
    await until("it reads", () => p.titled("ready-plain"));
    await paste(p.session, "a\nb");
    await until("it read the plain paste", () => p.titled("plain "));
    await paste(p.session, ".");
    await until("it asked for brackets", () => p.titled("ready-bracketed"));
    await paste(p.session, "a\nb");
    await until("it read the bracketed paste", () => p.titled("bracketed "));
    expect(p.titles()).toEqual(["ready-plain", `plain ${hex("a\rb")}`, "ready-bracketed", `bracketed ${hex("\x1b[200~a\rb\x1b[201~")}`]);
  });

  it("sends a paste, then its Enter, and two inputs in the order the page sent them", async () => {
    const p = await program(String.raw`title ready; title "typed $(bytes 8)"`);
    await until("it reads", () => p.titled("ready"));
    // Out in one breath, neither waiting for the other.
    const sent = [paste(p.session, "one", true), paste(p.session, "two", true)];
    await Promise.all(sent);
    await until("it read both", () => p.titled("typed "));
    expect(p.titles()).toEqual(["ready", `typed ${hex("one\rtwo\r")}`]);
  });

  it("sizes the program's terminal as the layout shows it", async () => {
    const p = await program(String.raw`trap 'title "size $(stty size)"' WINCH
title "size $(stty size)"
while :; do sleep 0.05; done`);
    await until("it said its first size", () => p.titled("size "));
    // 800 × 480 CSS px on the host's 16 × 32 cell at 2×: 100 × 30.
    const layout: Layout = { epoch: 1, shown: [{ view: 1, rect: { x: 0, y: 0, width: 800, height: 480 }, clip: null }], ghost: null, blur: 0 };
    const terminals: ViewTerminal[] = [{ view: 1, session: p.session, form: null, input: true }];
    await invoke("term_layout", { layout, terminals });
    await until("the new size reached it", () => p.titles().includes("size 30 100"));
    expect(p.titles()).toEqual(["size 24 80", "size 30 100"]);
  });

  it("sizes a terminal shown in two views as the view listed first", async () => {
    const p = await program(String.raw`trap 'title "size $(stty size)"' WINCH
title "size $(stty size)"
while :; do sleep 0.05; done`);
    await until("it said its first size", () => p.titled("size "));
    // On the host's 16 × 32 cell at 2×: 100 × 30, and 60 × 20.
    const hole = (view: number) => ({ view, rect: view === 1 ? { x: 0, y: 0, width: 800, height: 480 } : { x: 0, y: 480, width: 480, height: 320 }, clip: null });
    const wide: ViewTerminal = { view: 1, session: p.session, form: null, input: true };
    const narrow: ViewTerminal = { view: 2, session: p.session, form: null, input: true };
    const first: Layout = { epoch: 1, shown: [hole(1), hole(2)], ghost: null, blur: 0 };
    await invoke("term_layout", { layout: first, terminals: [wide, narrow] });
    await until("the wide view's size reached it", () => p.titles().includes("size 30 100"));
    const swapped: Layout = { epoch: 2, shown: [hole(2), hole(1)], ghost: null, blur: 0 };
    await invoke("term_layout", { layout: swapped, terminals: [narrow, wide] });
    await until("the narrow view's size reached it", () => p.titles().includes("size 20 60"));
    expect(p.titles()).toEqual(["size 24 80", "size 30 100", "size 20 60"]);
  });

  it("copies a terminal's 200 000 lines from the core to the clipboard port, and says how many and how big", async () => {
    // The history keeps 200 000 rows, set before the program opens; it
    // prints its numbered lines and then names itself. The harness has no
    // clipboard plugin: the text goes to the port, and this machine's
    // pasteboard is left alone.
    const p = await program(String.raw`awk 'BEGIN { for (i = 1; i <= 200000; i++) printf "%d\r\n", i }'; title printed`, () => invoke("term_history_limit", { rows: 200_000 }));
    await until("it printed every line", () => p.titled("printed"));
    const copied = await invoke<Copied>("term_copy", { session: p.session });
    const text = Array.from({ length: 200_000 }, (_, i) => String(i + 1)).join("\n");
    expect(copied).toEqual({ kind: "text", lines: 200_000, bytes: new TextEncoder().encode(text).length } satisfies Copied);
  });

  it("sends Shift+Enter, pressed, as KeepDeck's CSI 13;2u", async () => {
    const p = await program(String.raw`title ready; title "key $(upto 75)"`);
    await until("it reads", () => p.titled("ready"));
    expect(await inputTerminal(p.session, press("Enter", { shift: true }))).toBe("taken");
    await until("it read the key", () => p.titled("key "));
    expect(p.titles()).toEqual(["ready", `key ${hex("\x1b[13;2u")}`]);
  });

  it("writes nothing the person types through a view without input, pages it, and reads the key once the view takes input", async () => {
    // Sixty lines, then the first byte it reads, whoever sent it.
    const p = await program(String.raw`i=1; while [ $i -le 60 ]; do printf 'line %d\r\n' $i; i=$((i+1)); done; title ready; title "read $(bytes 1)"; while :; do sleep 0.05; done`);
    await until("it reads", () => p.titled("ready"));
    // 80 × 24 on the host's 16 × 32 cell at 2×.
    const layout: Layout = { epoch: 1, shown: [{ view: 1, rect: { x: 0, y: 0, width: 640, height: 384 }, clip: null }], ghost: null, blur: 0 };
    const view = (input: boolean): ViewTerminal[] => [{ view: 1, session: p.session, form: null, input }];
    await invoke("term_layout", { layout, terminals: view(false) });
    const mark = host().tape.length;
    expect(await inputTerminal(p.session, press("Char", { code: "Letter", value: 88, char: "x", text: "x" }))).toBe("taken");
    expect(await inputTerminal(p.session, { kind: "text", text: "y", submit: true, by: "person", view: 1 })).toBe("taken");
    // Its page keys page it: line 20 shows only a page up from the bottom.
    await inputTerminal(p.session, press("PageUp", { shift: true }));
    await until("it paged", () => displayed(host(), mark).some((call) => call.display === "show" && call.view === 1 && call.text.includes("line 20\n")));
    await invoke("term_layout", { layout: { ...layout, epoch: 2 }, terminals: view(true) });
    await inputTerminal(p.session, press("Char", { code: "Letter", value: 90, char: "z", text: "z" }));
    await until("it read a key", () => p.titled("read "));
    expect(p.titles()).toEqual(["ready", `read ${hex("z")}`]);
  });

  it("holds the deck's paste until 1.5 s after the open, and writes the person's key at once", async () => {
    const opened = Date.now();
    const p = await program(String.raw`title ready; title "first $(bytes 1)"; title "then $(bytes 4)"`);
    const deck: Input = { kind: "paste", text: "deck", submit: false, by: "deck" };
    expect(await inputTerminal(p.session, deck)).toBe("taken");
    await until("it reads", () => p.titled("ready"));
    await inputTerminal(p.session, press("Char", { code: "Letter", value: 88, char: "x", text: "x" }));
    await until("it read the person's key", () => p.titled("first "));
    await until("it read the deck's paste", () => p.titled("then "));
    expect(Date.now() - opened).toBeGreaterThanOrEqual(1_500);
    expect(p.titles()).toEqual(["ready", `first ${hex("x")}`, `then ${hex("deck")}`]);
  });

  it("searches a view's lines for whole words in Cyrillic and CJK, steps to an older hit, refuses a broken pattern, and ends", async () => {
    const p = await program(String.raw`printf '%s\r\n' 'файлы мой файл.' '(файл) файл_1' '这是中文测试' 'コンピュータプログラム'; title printed; while :; do sleep 0.05; done`);
    await until("it printed its lines", () => p.titled("printed"));
    const layout: Layout = { epoch: 1, shown: [{ view: 1, rect: { x: 0, y: 0, width: 640, height: 384 }, clip: null }], ghost: null, blur: 0 };
    await invoke("term_layout", { layout, terminals: [{ view: 1, session: p.session, form: null, input: true }] satisfies ViewTerminal[] });
    const findings = () => p.heard.flatMap((fact) => (fact.kind === "found" && fact.view === 1 ? [fact.findings] : []));
    const search = async (search: Search, told: number) => {
      expect(await searchTerminal(p.session, 1, search)).toBe("taken");
      await until(`the view told its search ${told} times`, () => findings().length >= told);
    };
    const wholeWord = (query: string, asked: number): Search => ({ kind: "find", query, options: { matchCase: false, regex: false, wholeWord: true }, offered: false, asked });
    const counted = (asked: number, query: string, count: number, current: number): Findings => ({ kind: "counted", asked, query, count, current, scanning: false, incomplete: false });

    // «мой файл.» and «(файл)»; neither «файлы» nor «файл_1».
    await search(wholeWord("файл", 1), 1);
    await search({ kind: "older" }, 2);
    // A CJK character joins no neighbour: a word inside a run of them.
    await search(wholeWord("中文", 2), 3);
    await search(wholeWord("プログラム", 3), 4);
    await search({ kind: "find", query: "(", options: { matchCase: false, regex: true, wholeWord: false }, offered: false, asked: 4 }, 5);
    await search({ kind: "end" }, 6);
    expect(findings()).toEqual([counted(1, "файл", 2, 1), counted(1, "файл", 2, 2), counted(2, "中文", 1, 1), counted(3, "プログラム", 1, 1), { kind: "refused", asked: 4, query: "(", refusal: "syntax" }, { kind: "ended", asked: 4 }] satisfies Findings[]);
  });

  it("brackets a dropped image's path whatever the program asked, and leaves another path raw", async () => {
    const dropped = "\x1b[200~/tmp/a b.png\x1b[201~ /src";
    const p = await program(String.raw`title ready; title "dropped $(bytes ${new TextEncoder().encode(dropped).length})"`);
    await until("it reads", () => p.titled("ready"));
    const paths = [
      { path: "/tmp/a b.png", image: true },
      { path: "/src", image: false },
    ];
    await inputTerminal(p.session, { kind: "drop", paths });
    await until("it read the paths", () => p.titled("dropped "));
    expect(p.titles()).toEqual(["ready", `dropped ${hex(dropped)}`]);
  });
});
