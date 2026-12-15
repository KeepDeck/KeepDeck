// @vitest-environment happy-dom
import { afterEach, describe, expect, it } from "vitest";
import { startTerminalSurface } from "../../app/terminalSurface";
import { NO_CALLS } from "../../app/terminalSurface.test-support";
import type { ViewId } from "../../ipc/generated/terminal/ViewId";
import { openSession } from "../../ipc/session";
import { copyTerminal, inputTerminal, searchTerminal, selectTerminal, terminalLink } from "../../ipc/terminal";
import { startDeck, type Deck } from "./deck";
import { useHost } from "./host";
import { displayed, heardFrom, laid, paneShell } from "./terminals";

/** Whether a fact the page's channel heard names `view`. */
const names = (fact: unknown, view: ViewId): boolean => typeof fact === "object" && fact !== null && "view" in fact && fact.view === view;

/**
 * Holes registered on the page and let go, one after another, each showing
 * the one terminal a view that stays shows too: the page tells the core each
 * hole let go — shown, or hidden first — and the core forgets its view, on
 * the display and in its doors, while its terminal prints on. Seen on the
 * pipe, as the app says it: the page's layouts, the display's calls, the
 * channel's facts and the doors' answers.
 */
describe("a terminal view the page lets go, on the app itself", () => {
  const host = useHost();
  let deck: Deck | null = null;

  afterEach(() => {
    deck?.dispose();
    deck = null;
  });

  const until = (label: string, ok: () => boolean) => host().until(label, ok, 15_000);

  /** Where on the tape the display was told `call` of `view` — "forget" a
   * view the page let go, "release" one gone with its terminal — from
   * `mark` on; -1 while it was not. */
  const toldAt = (call: "forget" | "release", view: ViewId, mark: number): number =>
    host().tape.findIndex(({ way, line }, at) => {
      if (at < mark || way !== "← host" || !line.includes(`"display":"${call}"`)) return false;
      const said: unknown = JSON.parse(line);
      return typeof said === "object" && said !== null && "view" in said && said.view === view;
    });

  it("is forgotten on the display in the layout that tells it, and nothing names it after, its terminal shown on in the view that stays", async () => {
    const start = host().tape.length;
    const d = (deck = await startDeck(host()));
    await d.workspaceUp();
    const surface = startTerminalSurface(d.runtime.terminals, { phase: d.runtime.windowPhase, measure: d.runtime.stageMeasure, gesture: d.runtime.stageGesture }, d.runtime.hints);
    const launch = await d.leaseLaunch();
    const session = await openSession(
      paneShell(String.raw`i=0
while :; do i=$((i+1)); printf '\r\ntick %d' "$i"; sleep 0.05; done`),
      launch.permit,
      launch.owner,
      () => {},
    );
    /** A box on the page, shown, `y` from its top. */
    const box = (y: number): HTMLElement => {
      const element = document.body.appendChild(document.createElement("div"));
      element.style.visibility = "visible";
      element.getBoundingClientRect = () => new DOMRect(0, y, 800, 160);
      return element;
    };
    const shows = (view: ViewId, mark: number) => displayed(host(), mark).some((call) => call.display === "show" && call.view === view);

    // The view that stays: 1.
    surface.hole(box(0), session.id, NO_CALLS);
    await until("the view that stays shows its terminal", () => shows(1, start));

    const letGo: { view: ViewId; at: number }[] = [];
    for (let time = 1; time <= 6; time += 1) {
      const view = time + 1;
      const mark = host().tape.length;
      const element = box(200);
      const hole = surface.hole(element, session.id, NO_CALLS);
      await until(`view ${view} shows its terminal`, () => shows(view, mark));
      expect(await selectTerminal(session.id, view, "all")).toBe("taken");
      await until(`view ${view} selects`, () => heardFrom(host(), mark).some((fact) => JSON.stringify(fact) === JSON.stringify({ kind: "selected", view, has: true })));
      if (time === 5) {
        // Hidden first — a dock tab not shown: laid out no more, and still
        // the page's, so nothing is let go.
        const hiding = host().tape.length;
        element.style.visibility = "hidden";
        await until(`view ${view} laid out no more`, () => laid(host(), hiding).length > 0);
        expect(laid(host(), hiding).map(({ layout }) => [layout.shown.map((placed) => placed.view), layout.gone])).toEqual([[[1], []]]);
      }
      // Let go — the fifth while hidden, which moves nothing on the page —
      // and told the core in the next layout, the display forgetting its
      // view in that layout's step: its panes go as that layout is placed.
      const letting = host().tape.length;
      hole.release();
      element.remove();
      await until(`view ${view} forgotten on the display`, () => toldAt("forget", view, letting) >= 0);
      const told = laid(host(), letting);
      expect(told.map(({ layout }) => [layout.shown.map((placed) => placed.view), layout.gone])).toEqual([[[1], [view]]]);
      const calls = displayed(host(), letting);
      const placedAt = calls.findIndex((call) => call.display === "place" && call.epoch === told[0].layout.epoch);
      expect(calls[placedAt + 1]).toEqual({ display: "forget", view });
      // Every door that names it refuses it.
      expect(await inputTerminal(session.id, { kind: "focus", view, on: true })).toBe("viewGone");
      expect(await selectTerminal(session.id, view, "all")).toBe("viewGone");
      expect(await searchTerminal(session.id, view, { kind: "end" })).toBe("viewGone");
      expect(await copyTerminal(session.id, view)).toEqual({ kind: "nothing" });
      expect(await terminalLink(session.id, view, { x: 8, y: 8 })).toBeNull();
      letGo.push({ view, at: toldAt("forget", view, letting) });
    }

    // The program prints on, shown in the view that stays; no view let go is
    // shown again, and no fact names one.
    const printing = host().tape.length;
    await until("the view that stays shown on", () => displayed(host(), printing).filter((call) => call.display === "show" && call.view === 1).length >= 3);
    for (const { view, at } of letGo) {
      expect(displayed(host(), at + 1).filter((call) => "view" in call && call.view === view)).toEqual([]);
      expect(heardFrom(host(), at + 1).filter((fact) => names(fact, view))).toEqual([]);
    }
    // Each told gone once, in the one layout that let it go.
    expect(laid(host(), start).flatMap(({ layout }) => layout.gone ?? [])).toEqual([2, 3, 4, 5, 6, 7]);

    // The session released: its terminal lets go of the view that stays,
    // and of none the page let go before.
    const releasing = host().tape.length;
    expect(await session.release()).toBe("freed");
    await until("the view that stays let go, its terminal freed", () => toldAt("release", 1, releasing) >= 0 && heardFrom(host(), releasing).some((fact) => JSON.stringify(fact) === JSON.stringify({ kind: "freed", session: session.id })));
    const views = (call: "forget" | "release") => displayed(host(), start).flatMap((said) => (said.display === call ? [said.view] : []));
    expect([views("forget"), views("release")]).toEqual([[2, 3, 4, 5, 6, 7], [1]]);
  });
});
