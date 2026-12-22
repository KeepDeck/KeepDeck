// @vitest-environment happy-dom
import { afterEach, describe, expect, it } from "vitest";
import type { Action } from "../../ipc/generated/terminal/Action";
import type { Button } from "../../ipc/generated/terminal/Button";
import type { Input } from "../../ipc/generated/terminal/Input";
import type { Layout } from "../../ipc/generated/terminal/Layout";
import type { TerminalFact } from "../../ipc/generated/terminal/TerminalFact";
import { openSession } from "../../ipc/session";
import { claimTerminalWheel, copyTerminal, inputTerminal, layoutTerminals, selectTerminal, terminalLink } from "../../ipc/terminal";
import { startDeck, type Deck } from "./deck";
import { useHost } from "./host";
import { claimTerminals, displayed, hex, paneShell } from "./terminals";

/**
 * The pointer over a terminal's view, through the core's doors, on the app
 * itself: a Pane program shown in view 1 of a layout, its hole at the
 * window's corner, 80 × 24 cells of 8 × 16 CSS px on the host's display. The
 * page's pointer goes in with the terminal's input; what the view says of
 * it comes back as facts; the copy, the select, the link and the wheel are
 * doors of their own.
 */
describe("the pointer over a terminal's view, through the core's doors", () => {
  const host = useHost();
  let deck: Deck | null = null;

  afterEach(() => {
    deck?.dispose();
    deck = null;
  });

  const until = (label: string, ok: () => boolean) => host().until(label, ok, 15_000);

  /** `script` run in a Pane session and shown in view 1, once it said it is
   * ready: what the terminals told the page. */
  async function shown(script: string) {
    const d = (deck = await startDeck(host()));
    await d.workspaceUp();
    const facts = await claimTerminals();
    const launch = await d.leaseLaunch();
    const session = await openSession(paneShell(script), launch.permit, launch.owner, () => {});
    await until("it is ready", () => facts.titles(session.id).includes("ready"));
    const mark = host().tape.length;
    const layout: Layout = { epoch: 1, shown: [{ view: 1, rect: { x: 0, y: 0, width: 640, height: 384 }, clip: null }], ghost: null, blur: 0 };
    await layoutTerminals(layout, [{ view: 1, session: session.id, form: null, input: true }]);
    await until("its view shown", () => displayed(host(), mark).some((call) => call.display === "show" && call.view === 1));
    return { session: session.id, facts };
  }

  /** The pointer over view 1 at (x, y), nothing held. */
  const pointer = (action: Action, button: Button, x: number, y: number): Input => ({
    kind: "pointer",
    view: 1,
    pointer: { at: { x, y }, button, action, clicks: 1, mods: { shift: false, alt: false, ctrl: false, meta: false } },
  });

  it("writes a click's SGR report to a program that asked for the mouse in SGR", async () => {
    // A program hears the mouse only in SGR (`?1006`): one that asks for
    // `?1000` alone hears nothing, and its clicks stay the terminal's.
    const p = await shown(String.raw`printf '\033[?1000h\033[?1006h'; title ready; title "click $(bytes 18)"`);
    // On the third cell of the first row, pressed and let go.
    expect(await inputTerminal(p.session, pointer("down", "left", 20, 8))).toBe("taken");
    await inputTerminal(p.session, pointer("up", "left", 20, 8));
    await until("it read the click", () => p.facts.titles(p.session).some((title) => title.startsWith("click ")));
    // CSI <, the button (0, the left), its column and row from 1, then M
    // pressed and m let go.
    expect(p.facts.titles(p.session)).toEqual(["ready", `click ${hex("\x1b[<0;3;1M\x1b[<0;3;1m")}`]);
  });

  it("selects by a drag and copies the view's selection, selects all, finds a link and says what the pointer shows", async () => {
    const p = await shown(String.raw`printf 'hello https://a.b/c'; title ready; sleep 30`);
    const told = (fact: TerminalFact) => p.facts.heard.some((heard) => JSON.stringify(heard) === JSON.stringify(fact));
    // A drag over `hello`, to the boundary after its last cell.
    for (const [action, x] of [["down", 1], ["move", 39], ["up", 39]] as const) await inputTerminal(p.session, pointer(action, "left", x, 8));
    await until("the view says it selects", () => told({ kind: "selected", view: 1, has: true }));
    expect(await copyTerminal(p.session, 1)).toEqual({ kind: "text", lines: 1, bytes: 5 });

    expect(await selectTerminal(p.session, 1, "all")).toBe("taken");
    expect(await copyTerminal(p.session, 1)).toEqual({ kind: "text", lines: 1, bytes: "hello https://a.b/c".length });

    // Over the URL's second cell, nothing held.
    expect(await terminalLink(p.session, 1, { x: 60, y: 8 })).toEqual({ kind: "url", target: "https://a.b/c" });
    expect(await terminalLink(p.session, 1, { x: 300, y: 8 })).toBeNull();
    await inputTerminal(p.session, pointer("move", "none", 60, 8));
    await until("the view says a link is under the pointer", () => told({ kind: "hover", view: 1, cursor: "pointer", link: true }));
    // The wheel's door takes a claim: a gesture the display holds is the
    // view's (the host's display holds none; the glue's tests bind one).
    await claimTerminalWheel(1, { x: 60, y: 8 });
  });

  it("finds a task's number as the app's own, and leaves one in a file's path to the file", async () => {
    const p = await shown(String.raw`printf 'see task-12 docs/task-3.md'; title ready; sleep 30`);
    expect(await terminalLink(p.session, 1, { x: 60, y: 8 })).toEqual({ kind: "reference", target: "task-12" });
    expect(await terminalLink(p.session, 1, { x: 150, y: 8 })).toEqual({ kind: "path", target: "docs/task-3.md" });
  });
});
