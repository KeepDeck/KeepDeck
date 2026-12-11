// @vitest-environment happy-dom
import { afterEach, describe, expect, it } from "vitest";
import type { Layout } from "../../ipc/generated/terminal/Layout";
import type { TerminalFact } from "../../ipc/generated/terminal/TerminalFact";
import { openSession } from "../../ipc/session";
import { layoutTerminals } from "../../ipc/terminal";
import { startDeck, type Deck } from "./deck";
import { useHost } from "./host";
import { claimTerminals, displayed, hostText, paneShell } from "./terminals";

/** What the host's display says of itself as it attaches, as the page hears
 * it. */
const ATTACHED: TerminalFact[] = [
  { kind: "transparency", on: true },
  { kind: "scale", scale: 2 },
  { kind: "cellMetrics", cell: { width: 16, height: 32 } },
  { kind: "scrollerStyle", style: "overlay", track: 0 },
];

/**
 * The window's display through the terminal core's doors, on the app
 * itself: the host's display records what it is told and says it on the
 * pipe. The first claim attaches it, at the page's text, and what it says
 * of itself reaches the page; every later claim is a new page life that
 * hears it again; a layout is placed on it, and a Pane program's output is
 * shown in the view the layout lists it in, until its release lets the view
 * go — the page hearing of the terminal last that it is freed.
 */
describe("the window's terminal display, through the core's doors", () => {
  const host = useHost();
  let deck: Deck | null = null;

  afterEach(() => {
    deck?.dispose();
    deck = null;
  });

  const until = (label: string, ok: () => boolean) => host().until(label, ok, 15_000);

  it("is attached at the first claim's text, and each claim hears what it says of itself", async () => {
    const mark = host().tape.length;
    const first = await claimTerminals();
    await until("the display's facts came", () => first.heard.length >= ATTACHED.length);
    expect(first.heard).toEqual(ATTACHED);
    expect(displayed(host(), mark)).toEqual([{ display: "attached", text: hostText }]);

    const second = await claimTerminals(undefined, { size: 20, lineHeight: 24 });
    await until("its facts came again", () => second.heard.length >= ATTACHED.length);
    expect(second.heard).toEqual(ATTACHED);
    expect(displayed(host(), mark)).toEqual([{ display: "attached", text: hostText }, { display: "connect" }]);
  });

  it("places a layout, shows its view's program, and lets the view go at the release, the page told last", async () => {
    const d = (deck = await startDeck(host()));
    await d.workspaceUp();
    const facts = await claimTerminals();
    const launch = await d.leaseLaunch();
    // It goes on writing after its release: none of it is shown.
    const session = await openSession(paneShell(String.raw`printf 'hello'; title ready; while :; do sleep 0.05; printf .; done`), launch.permit, launch.owner, () => {});
    await until("it printed", () => facts.titles(session.id).includes("ready"));

    const mark = host().tape.length;
    const rect = { x: 12, y: 40, width: 1280, height: 768 };
    const layout: Layout = { epoch: 1, shown: [{ view: 1, rect, clip: null }], ghost: null, blur: 0 };
    await layoutTerminals(layout, [{ view: 1, session: session.id, cols: 80, rows: 24, input: true }]);
    const shown = () => displayed(host(), mark).some((call) => call.display === "show" && call.view === 1 && call.text.startsWith("hello"));
    await until("its output shown in its view", shown);
    expect(displayed(host(), mark)[0]).toEqual({ display: "place", epoch: 1, shown: [{ view: 1, rect }] });

    expect(await session.release()).toBe("freed");
    await until("its last word", () => facts.heard.some((fact) => fact.kind === "freed"));
    // Its feeder lets the view go, then says its last word, then ends: what
    // it told the display is on the tape before the page hears it.
    const told = facts.heard.filter((fact) => "session" in fact && fact.session === session.id);
    expect(told[told.length - 1]).toEqual({ kind: "freed", session: session.id } satisfies TerminalFact);
    const calls = displayed(host(), mark);
    const released = calls.findIndex((call) => call.display === "release" && call.view === 1);
    expect(released).toBeGreaterThan(0);
    expect(calls.slice(released + 1).filter((call) => call.display === "show")).toEqual([]);
  });
});
