// @vitest-environment happy-dom
import { TERMINAL_THEME } from "@keepdeck/terminal-kit";
import { afterEach, describe, expect, it, vi } from "vitest";
import { startTerminalSurface, type HoleCalls } from "../../app/terminalSurface";
import type { SessionId } from "../../ipc/generated/lifecycle/SessionId";
import type { CssRect } from "../../ipc/generated/terminal/CssRect";
import type { Layout } from "../../ipc/generated/terminal/Layout";
import type { ViewTerminal } from "../../ipc/generated/terminal/ViewTerminal";
import { openSession } from "../../ipc/session";
import { markerTransform } from "../../presentation/terminal/surfaceLayout";
import { TERMINAL_TEXT, terminalTheme } from "../../presentation/terminal/terminalTheme";
import { appCss } from "../../styles/testSupport";
import { startDeck, type Deck } from "./deck";
import { callsOf, useHost, type Host } from "./host";
import { displayed, paneShell, type Displayed } from "./terminals";

/** Holes whose links go nowhere: no case here clicks one. */
const NO_CALLS: HoleCalls = { open() {}, hint() {}, find() {}, found() {} };

/** One term_layout call as the page made it. */
interface Laid {
  layout: Layout;
  terminals: ViewTerminal[];
}

function isLaid(call: unknown): call is Laid {
  return typeof call === "object" && call !== null && "layout" in call && "terminals" in call;
}

/** Every layout the page sent from `mark` on, in order. */
const laid = (host: Host, mark: number): Laid[] => callsOf(host, "term_layout", mark).filter(isLaid);

/** What the page's channel heard from `mark` on the tape, in order. */
function heardFrom(host: Host, mark: number): unknown[] {
  return host.tape.slice(mark).flatMap(({ way, line }) => {
    if (way !== "← host" || !line.startsWith('{"channel"')) return [];
    const said: unknown = JSON.parse(line);
    return typeof said === "object" && said !== null && "message" in said ? [said.message] : [];
  });
}

/** Each title `session`'s program set from `mark` on, as the page's channel
 * heard them — a title told again in a row once. Such a program says what it
 * read through its title: the page hears nothing else of it. */
function titlesFrom(host: Host, session: SessionId, mark = 0): string[] {
  const titles: string[] = [];
  for (const fact of heardFrom(host, mark)) {
    if (typeof fact !== "object" || fact === null || !("kind" in fact) || fact.kind !== "title") continue;
    if (!("session" in fact) || fact.session !== session || !("title" in fact) || typeof fact.title !== "string") continue;
    if (fact.title !== titles[titles.length - 1]) titles.push(fact.title);
  }
  return titles;
}

/** The place the display was told for `epoch`, from `mark` on, if it was. */
function placed(host: Host, mark: number, epoch: number): Displayed | undefined {
  return displayed(host, mark).find((call) => call.display === "place" && call.epoch === epoch);
}

/** After the frame the page has asked for by now. */
const nextFrame = () => new Promise<void>((resolve) => requestAnimationFrame(() => resolve()));

/**
 * The browser's watchers of a box's size and of the screen's resolution, as
 * the test drives them: happy-dom's ResizeObserver never says a box changed
 * size, and its matchMedia never says a query's answer changed. Each stand-in
 * keeps what the page asked it to watch, and says a change only of that.
 */
function watchers() {
  const sized = new Map<Element, () => void>();
  let resolution: (() => void)[] = [];
  class ResizeWatcher {
    constructor(private readonly told: () => void) {}
    observe(target: Element) {
      sized.set(target, this.told);
    }
    unobserve(target: Element) {
      sized.delete(target);
    }
    disconnect() {}
  }
  const matchMedia = (query: string) => ({
    matches: true,
    media: query,
    // A change of answer is said once to each listener, as `{ once: true }`
    // asks; only the resolution's queries are watched here.
    addEventListener(type: string, changed: () => void) {
      if (type === "change" && query.startsWith("(resolution:")) resolution.push(changed);
    },
    removeEventListener() {},
  });
  vi.stubGlobal("ResizeObserver", ResizeWatcher);
  vi.stubGlobal("matchMedia", matchMedia);
  return {
    /** `element`'s box changed size: said if it is watched. */
    resized(element: Element) {
      sized.get(element)?.();
    },
    /** The screen's resolution changed: said to whoever listens for it. */
    rescaled() {
      const told = resolution;
      resolution = [];
      for (const changed of told) changed();
    },
    /** How many listen for the next change of resolution. */
    listening: () => resolution.length,
  };
}

/**
 * The page's terminal surface on the app itself, its holes' boxes given
 * (the test's page lays nothing out): the host's display attaches at the
 * runtime's claim, says it shows through at scale 2 with a 16 × 32 cell,
 * and says on the pipe what it is told. One page life, one surface: the
 * scenario runs as that life does, from the claim to a terminal's release.
 */
describe("the page's terminal surface, on the app itself", () => {
  const host = useHost();
  let deck: Deck | null = null;
  let sheet: HTMLStyleElement | null = null;

  afterEach(() => {
    deck?.dispose();
    deck = null;
    sheet?.remove();
    sheet = null;
    vi.unstubAllGlobals();
  });

  const until = (label: string, ok: () => boolean) => host().until(label, ok, 15_000);

  it("places every hole of the runtime's claim in its frame once per change, blurred and cut as the page is, and hears what the terminals tell it", async () => {
    // The display's cell is held on its way: until the page knows it, no
    // hole is sized, and so none is shown.
    const cell = host().hold({ heard: '"kind":"cellMetrics"' });

    // The runtime claims at its start, in the page's theme and text.
    const start = host().tape.length;
    const d = (deck = await startDeck(host()));
    await d.workspaceUp();
    expect(callsOf(host(), "term_claim", start)).toEqual([{ theme: terminalTheme(TERMINAL_THEME), text: TERMINAL_TEXT, facts: expect.any(String) }]);

    // The first layout — with no hole, empty — comes once the surface
    // starts on the claim, the marker at epoch 1.
    const watched = watchers();
    const surface = startTerminalSurface(d.runtime.terminals);
    await until("the first layout was placed", () => displayed(host(), start).some((call) => call.display === "place"));
    expect(displayed(host(), start)).toEqual([
      { display: "attached", text: TERMINAL_TEXT },
      { display: "place", epoch: 1, shown: [] },
    ]);
    expect(laid(host(), start)).toEqual([{ layout: { epoch: 1, shown: [], ghost: null, blur: 0 }, terminals: [] }]);
    const marker = document.querySelector<HTMLElement>(".terminal-marker");
    expect([marker?.parentElement, marker?.style.width, marker?.style.height, marker?.style.transform]).toEqual([document.body, "3px", "5px", "translateX(3px)"]);
    // The display shows through: the root says so, for the chain to the holes.
    await until("the root shows the display through", () => document.documentElement.getAttribute("data-terminals") === "below");

    const launch = await d.leaseLaunch();
    const session = await openSession(
      paneShell(String.raw`trap 'title "size $(stty size)"' WINCH
printf hello; title ready
while :; do sleep 0.05; done`),
      launch.permit,
      launch.owner,
      () => {},
    );
    const titles = () => titlesFrom(host(), session.id, start);
    // Its title is held behind the cell too: the host says it on the pipe.
    await until("its program is ready", () => host().tape.some(({ line }) => line.includes('"kind":"title"') && line.includes('"title":"ready"')));

    // A hole for it, in a workspace that is shown — not sized while the
    // cell is not known; once it is, placed at its box, its terminal sized
    // in the display's cells, its output shown in its view.
    const workspace = document.createElement("div");
    workspace.style.visibility = "visible";
    const element = workspace.appendChild(document.createElement("div"));
    // A word beside it, which a view changes in place.
    const word = workspace.appendChild(document.createTextNode("Restart agent"));
    document.body.append(workspace);
    let rect: CssRect = { x: 12, y: 40, width: 800, height: 480 };
    element.getBoundingClientRect = () => new DOMRect(rect.x, rect.y, rect.width, rect.height);
    const holed = host().tape.length;
    const letGo = surface.hole(element, session.id, NO_CALLS).release;
    await nextFrame();
    expect(laid(host(), holed)).toEqual([]);
    cell.release();
    await until("its output shown in its view", () => displayed(host(), holed).some((call) => call.display === "show" && call.view === 1 && call.text.startsWith("hello")));
    expect(laid(host(), holed)).toEqual([
      {
        layout: { epoch: 2, shown: [{ view: 1, rect, clip: null }], ghost: null, blur: 0 },
        terminals: [{ view: 1, session: session.id, cols: 100, rows: 30, input: true }],
      },
    ]);
    expect(displayed(host(), holed)[0]).toEqual({ display: "place", epoch: 2, shown: [{ view: 1, rect }] });
    await until("its program heard its hole's size", () => titles().includes("size 30 100"));
    expect(titles()).toEqual(["ready", "size 30 100"]);

    // Its workspace hidden: the next layout lists it no more.
    const hidden = host().tape.length;
    workspace.style.visibility = "hidden";
    await until("the hidden hole left the layout", () => laid(host(), hidden).length > 0);
    expect(laid(host(), hidden).map(({ layout, terminals }) => [layout.shown, terminals])).toEqual([[[], []]]);

    // Shown again: listed, and its terminal shown in its view anew.
    const shown = host().tape.length;
    workspace.style.visibility = "visible";
    await until("shown again", () => {
      const calls = displayed(host(), shown);
      const placed = calls.findIndex((call) => call.display === "place" && call.shown.some((hole) => hole.view === 1));
      return placed >= 0 && calls.slice(placed + 1).some((call) => call.display === "show" && call.view === 1);
    });
    expect(laid(host(), shown).map(({ terminals }) => terminals)).toEqual([[{ view: 1, session: session.id, cols: 100, rows: 30, input: true }]]);

    // Three sizes, a frame each, in a burst: three layouts, and the program
    // hears one size, the last, once the burst is over.
    const burst = host().tape.length;
    for (const [width, height] of [
      [576, 320],
      [720, 416],
      [512, 288],
    ]) {
      rect = { ...rect, width, height };
      window.dispatchEvent(new Event("resize"));
      await nextFrame();
    }
    await until("the three were sent", () => laid(host(), burst).length >= 3);
    expect(laid(host(), burst).map(({ terminals }) => terminals.map(({ cols, rows }) => [cols, rows]))).toEqual([[[72, 20]], [[90, 26]], [[64, 18]]]);
    await until("its program heard the last size", () => titlesFrom(host(), session.id, burst).includes("size 18 64"));
    expect(titlesFrom(host(), session.id, burst)).toEqual(["size 18 64"]);

    // Each thing that may move a hole, alone, asks for the frame that sends
    // its new layout — one layout, in the next frame.
    const oneLaid = async (label: string, change: () => void): Promise<Laid> => {
      // Whatever was asked before is sent first.
      await nextFrame();
      await nextFrame();
      const mark = host().tape.length;
      change();
      await nextFrame();
      await until(label, () => laid(host(), mark).length > 0);
      await nextFrame();
      await nextFrame();
      expect(laid(host(), mark), label).toHaveLength(1);
      const [sent] = laid(host(), mark);
      // The display is told it as the page sent it.
      await until(`${label}, placed`, () => placed(host(), mark, sent.layout.epoch) !== undefined);
      return sent;
    };
    const oneLayout = async (label: string, change: () => void): Promise<ViewTerminal[]> => (await oneLaid(label, change)).terminals;
    // A change, and the frame it asks for over — what it sent, if anything,
    // is sent before whatever the next change sends.
    const settle = async (change: () => void): Promise<void> => {
      change();
      await nextFrame();
      await nextFrame();
    };
    const one = (cols: number, rows: number) => [{ view: 1, session: session.id, cols, rows, input: true }];
    // Its box resized, as the hole's own watcher says.
    expect(
      await oneLayout("a resized hole laid out", () => {
        rect = { ...rect, width: 640, height: 352 };
        watched.resized(element);
      }),
    ).toEqual(one(80, 22));
    // The screen's resolution changed; the watch is armed again for the next.
    expect(watched.listening()).toBe(1);
    expect(
      await oneLayout("laid out at a new resolution", () => {
        rect = { ...rect, width: 704, height: 384 };
        watched.rescaled();
      }),
    ).toEqual(one(88, 24));
    expect(watched.listening()).toBe(1);
    // A hole registered on a box already in the page, and let go.
    const second = workspace.appendChild(document.createElement("div"));
    second.getBoundingClientRect = () => new DOMRect(12, 440, 320, 160);
    let letGoSecond = () => {};
    expect(
      await oneLayout("a registered hole laid out", () => {
        letGoSecond = surface.hole(second, session.id, NO_CALLS).release;
      }),
    ).toEqual([...one(88, 24), { view: 2, session: session.id, cols: 40, rows: 10, input: true }]);
    expect(await oneLayout("a let-go hole laid out", () => letGoSecond())).toEqual(one(88, 24));
    // A word on the page changed in place — as React rewrites a lone text —
    // and moved the hole: laid out in the same frame, not one late.
    expect(
      await oneLayout("a hole a changed word moved laid out", () => {
        rect = { ...rect, height: 320 };
        word.data = "Restarting…";
      }),
    ).toEqual(one(88, 20));

    // The app's own stylesheet, for the scrims to blur as they ship.
    sheet = document.head.appendChild(document.createElement("style"));
    sheet.textContent = appCss;

    // A dialog's backdrop over the page: the terminals blur by the radius it
    // blurs the page by, in the layout and on the display, the holes as they
    // were — and are sharp again once it goes.
    const scrim = document.createElement("div");
    scrim.className = "modal-overlay";
    let mark = host().tape.length;
    const blurred = await oneLaid("blurred under a dialog's backdrop", () => document.body.append(scrim));
    expect(blurred).toEqual({ layout: { epoch: blurred.layout.epoch, shown: [{ view: 1, rect, clip: null }], ghost: null, blur: 2 }, terminals: one(88, 20) });
    expect(placed(host(), mark, blurred.layout.epoch)).toEqual({ display: "place", epoch: blurred.layout.epoch, shown: [{ view: 1, rect }], blur: 2 });
    mark = host().tape.length;
    const sharp = await oneLaid("sharp once the backdrop goes", () => scrim.remove());
    expect(sharp.layout.blur).toBe(0);
    expect(placed(host(), mark, sharp.layout.epoch)).toEqual({ display: "place", epoch: sharp.layout.epoch, shown: [{ view: 1, rect }] });
    // A peek, in an overlay of its own: blurred by its radius too. A
    // dialog's backdrop that joins it and goes again changes nothing — one
    // radius for every terminal — and so sends no layout. The overlay
    // hidden, as a resident one is, keeps its peek on the page with no box:
    // the terminals are sharp, and that is the one layout sent since.
    const overlay = document.body.appendChild(document.createElement("div"));
    const peek = document.createElement("div");
    peek.className = "peek";
    const peeked = await oneLaid("blurred under a peek", () => overlay.append(peek));
    expect(peeked.layout).toEqual({ epoch: peeked.layout.epoch, shown: [{ view: 1, rect, clip: null }], ghost: null, blur: 2 });
    mark = host().tape.length;
    await settle(() => document.body.append(scrim));
    await settle(() => scrim.remove());
    const boxless = await oneLaid("sharp under a peek with no box", () => {
      // The test's page lays nothing out: that a hidden overlay's peek has
      // no box is said here.
      const none: DOMRect[] = [];
      const noBoxes: DOMRectList = { length: 0, item: () => null, [Symbol.iterator]: () => none.values() };
      peek.getClientRects = () => noBoxes;
      overlay.hidden = true;
    });
    expect(boxless.layout.blur).toBe(0);
    expect(laid(host(), mark).map(({ layout }) => layout.blur)).toEqual([0]);
    await settle(() => overlay.remove());

    // The pane's workspace on the stage, and the dock floating over the
    // stage's right 340 px. Every change to the stage and the marker, as
    // one task wrote them: what one frame wrote.
    const stage = document.body.appendChild(document.createElement("div"));
    stage.className = "deck__stage";
    stage.getBoundingClientRect = () => new DOMRect(0, 0, 1200, 800);
    stage.append(workspace);
    const dock = document.createElement("aside");
    dock.className = "dock dock--floating";
    dock.getBoundingClientRect = () => new DOMRect(860, 0, 340, 800);
    const frames: Set<string>[] = [];
    const written = new MutationObserver((records) => {
      const targets = new Set(records.flatMap(({ target }) => (target === stage ? ["stage"] : target === marker ? ["marker"] : [])));
      if (targets.size > 0) frames.push(targets);
    });
    written.observe(document.body, { subtree: true, attributes: true, attributeFilter: ["style"] });
    // The hole across the dock's edge: it shows the part the dock leaves,
    // in the layout and on the display, its terminal at the hole's size —
    // and the stage is cut where the dock covers it, in the frame that
    // moved the marker to that layout.
    mark = host().tape.length;
    const cut = await oneLaid("cut under the dock", () => {
      rect = { x: 540, y: 40, width: 640, height: 320 };
      stage.after(dock);
    });
    const clip = { x: 540, y: 40, width: 320, height: 320 };
    expect(cut).toEqual({ layout: { epoch: cut.layout.epoch, shown: [{ view: 1, rect, clip }], ghost: null, blur: 0 }, terminals: one(80, 20) });
    expect(placed(host(), mark, cut.layout.epoch)).toEqual({ display: "place", epoch: cut.layout.epoch, shown: [{ view: 1, rect, clip }] });
    const claim = await d.runtime.terminals.claimed();
    if (claim?.kind !== "claimed") throw new Error("the surface lays out only on a claim");
    expect([stage.style.clipPath, marker?.style.transform]).toEqual(["inset(0px 340px 0px 0px)", markerTransform(cut.layout.epoch, claim.marker)]);
    expect(frames.filter((targets) => targets.has("stage"))).toEqual([new Set(["stage", "marker"])]);
    written.disconnect();
    // Wholly under the dock: not shown.
    const under = await oneLaid("not shown under the dock", () => {
      rect = { ...rect, x: 900, width: 240 };
      watched.resized(element);
    });
    expect([under.layout.shown, under.terminals]).toEqual([[], []]);
    // The dock gone: the stage whole, the hole shown whole again, and its
    // terminal shown in its view anew.
    mark = host().tape.length;
    dock.remove();
    await until("shown again as the dock goes", () => {
      const calls = displayed(host(), mark);
      const again = calls.findIndex((call) => call.display === "place" && call.shown.some((hole) => hole.view === 1));
      return again >= 0 && calls.slice(again + 1).some((call) => call.display === "show" && call.view === 1);
    });
    expect(laid(host(), mark).map(({ layout }) => layout.shown)).toEqual([[{ view: 1, rect, clip: null }]]);
    expect(stage.style.clipPath).toBe("");
    // The hole left of where the dock floats: the dock cuts the stage — the
    // page — and no hole, so it sends no layout, and the stage is cut all
    // the same; gone, it leaves the stage whole, again with no layout.
    await oneLayout("the hole left of the dock", () => {
      rect = { x: 12, y: 40, width: 640, height: 320 };
      watched.resized(element);
    });
    mark = host().tape.length;
    await settle(() => stage.after(dock));
    expect(stage.style.clipPath).toBe("inset(0px 340px 0px 0px)");
    // A hole off the stage, in the dock's box — as the dock's own terminal
    // will be: never cut, listed whole.
    const offStage = document.body.appendChild(document.createElement("div"));
    offStage.style.visibility = "visible";
    const inDock = { x: 870, y: 40, width: 320, height: 320 };
    offStage.getBoundingClientRect = () => new DOMRect(inDock.x, inDock.y, inDock.width, inDock.height);
    let letGoOffStage = () => {};
    const both = await oneLaid("a hole off the stage, in the dock's box, listed whole", () => {
      letGoOffStage = surface.hole(offStage, session.id, NO_CALLS).release;
    });
    expect(both.layout.shown).toEqual([
      { view: 1, rect, clip: null },
      { view: 3, rect: inDock, clip: null },
    ]);
    await settle(() => dock.remove());
    expect(stage.style.clipPath).toBe("");
    await oneLaid("the hole off the stage let go", () => letGoOffStage());
    expect(laid(host(), mark).map(({ layout }) => layout.shown.map(({ view }) => view))).toEqual([[1, 3], [1]]);
    offStage.remove();

    // Let go and released: the page hears its last word.
    letGo();
    expect(await session.release()).toBe("freed");
    await until("its last word heard", () => heardFrom(host(), burst).some((fact) => JSON.stringify(fact) === JSON.stringify({ kind: "freed", session: session.id })));

    // One epoch per layout sent, and a layout sent only when it changed.
    const sent = laid(host(), start);
    expect(sent.map(({ layout }) => layout.epoch)).toEqual(sent.map((_, i) => i + 1));
    const keys = sent.map(({ layout, terminals }) => JSON.stringify([layout.shown, terminals, layout.blur]));
    keys.slice(1).forEach((key, i) => expect(key).not.toBe(keys[i]));
    expect(sent[sent.length - 1]).toEqual({ layout: { epoch: sent.length, shown: [], ghost: null, blur: 0 }, terminals: [] });
  });
});
