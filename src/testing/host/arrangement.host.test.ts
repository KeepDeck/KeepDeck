// @vitest-environment happy-dom
import { afterEach, describe, expect, it } from "vitest";
import { isJsonRecord } from "@keepdeck/plugin-api";
import { arrangementTile } from "../../ipc/arrangement";
import type { StageMeasure } from "../../ipc/generated/arrangement/StageMeasure";
import type { Grid } from "../../ipc/generated/terminal/Grid";
import { tileAskOf } from "../../presentation/stage/frameKey";
import { startDeck, type Deck } from "./deck";
import { answersTo, callsOf, repliedTo, useHost } from "./host";
import { laid } from "./terminals";

/**
 * A tile's size, end to end on the app itself, with the page laid out as the
 * page lays it: the stage measured in the shell the window's phase lays,
 * marked by the settled window the phase's own fact names, and each pane on
 * a tile shown in its tile's hole, of the form the frame gives it, at that
 * stage. What is waited for is the program's own word — the size its
 * terminal was given — and the page's: the window's phase, the frame in.
 */
describe("a tile's size, on the host", () => {
  const host = useHost();
  let deck: Deck | null = null;

  afterEach(() => {
    deck?.dispose();
    deck = null;
  });

  /** The stage a scenario names: 800 × 500 px. */
  const STAGE = { width: 800, height: 500 };

  /** The stage measured at `STAGE`, marked by the settled window the shell
   *  stands in the view of now — as the page's surface measures it. */
  const measured = (d: Deck): StageMeasure => ({ area: STAGE, n: d.runtime.windowPhase.inView(), dock: false });

  /** The pane each call of the tile door from `mark` on asked about, in
   *  their order — of those answered only, with `answered`. */
  const tileAsks = (mark: number, answered = false): unknown[] =>
    (answered ? repliedTo : callsOf)(host(), "arrangement_tile", mark).map((args) =>
      isJsonRecord(args) && isJsonRecord(args.ask) ? args.ask.pane : null,
    );

  /** The grid the tile door gives `paneId`'s tile now, as the page asks it:
   *  in its team's frame, at the stage as last measured. */
  async function doorGrid(d: Deck, paneId: string): Promise<Grid> {
    const ws = d.workspace();
    const view = d.runtime.deckStore.getSnapshot().viewByWs[ws.id];
    const answer = await arrangementTile(tileAskOf(ws, view, d.pane(paneId), d.runtime.stageMeasure.current(), false));
    if (answer.kind !== "answered" || answer.size.kind !== "ready") throw new Error(`the tile door gave no size: ${JSON.stringify(answer)}`);
    return answer.size.grid;
  }

  /** Wait for `paneId`'s program to say the size it started in, and check it
   *  is its tile's, never resized since. */
  async function startedInItsTile(d: Deck, paneId: string): Promise<void> {
    const grid = await doorGrid(d, paneId);
    await host().until(`${paneId}'s program said the size it started in`, () => d.ptySize(paneId) !== null, 15_000);
    expect(d.ptySize(paneId)).toEqual({ grid, resized: 0 });
  }

  it("measures the stage marked by the settled window the shell stands in, and shows a tile's terminal in its hole's form at it — counted as the tile door counts it", async () => {
    const d = (deck = await startDeck(host(), { sizes: true }, { stage: STAGE, lay: "tiles" }));
    const phase = d.runtime.windowPhase.phase();
    expect(phase?.settled).toBe(true);
    expect(d.runtime.stageMeasure.current()).toEqual({ area: STAGE, n: phase?.n, dock: false });

    const mark = host().tape.length;
    const ws = await d.workspaceUp();
    const lead = await d.addAgent({ role: "lead" });
    await d.upAndBound(lead);
    // The stage at its cards: the lead is on no tile, and nothing is laid out.
    expect(laid(host(), mark)).toEqual([]);

    expect(await d.runtime.stageActions.enterTeam(ws.id, d.pane(lead).team.teamId)).toEqual({ kind: "done" });
    const shown = d.runtime.stageFrames.of(d.workspace(), d.runtime.deckStore.getSnapshot().viewByWs[ws.id]);
    const tile = shown?.frame.tiles.find(({ pane }) => pane === lead);
    if (!shown || !tile) throw new Error("the lead's team is open on no tile");
    await host().until("the lead's terminal is laid out on its tile", () => laid(host(), mark).length > 0);
    const [first] = laid(host(), mark);
    expect(first.layout.stage).toEqual(STAGE);
    expect(first.terminals).toEqual([{ view: first.layout.shown[0]?.view, session: d.session(lead), form: tile.hole, input: true }]);

    // The tile door counts the lead's first size from the same form at the
    // same stage: the size its view gives its terminal.
    const answer = await arrangementTile({ ...shown.ask, pane: lead, stage: d.runtime.stageMeasure.current(), dock: false });
    const grid: Grid | null = answer.kind === "answered" && answer.size.kind === "ready" ? answer.size.grid : null;
    if (grid === null) throw new Error(`the tile door gave no size: ${JSON.stringify(answer)}`);
    const heard = () => d.ptySize(lead)?.grid;
    await host().until("the lead's program heard its tile's size", () => heard()?.cols === grid.cols && heard()?.rows === grid.rows, 15_000);
    expect(heard()).toEqual(grid);
  });

  it("asks no lease for a pane while the stage is not measured, asks its size again only when a fact it waits on moved, and starts it in its tile's size once measured", async () => {
    const d = (deck = await startDeck(host(), { sizes: true }, { measured: false, lay: "tiles" }));
    // Each move of a fact a first size waits on, as the page hears it.
    let moved = 0;
    const count = () => (moved += 1);
    const stops = [d.runtime.windowPhase.subscribe(count), d.runtime.stageMeasure.subscribe(count), d.runtime.arrangementFeed.subscribe(count)];
    try {
      const mark = host().tape.length;
      await d.workspaceUp();
      const lead = await d.addAgent({ role: "lead" });
      const leadAsks = () => tileAsks(mark).filter((pane) => pane === lead).length;
      await host().until("the tile door answered for the lead", () => tileAsks(mark, true).includes(lead), 15_000);
      // The lead's size is asked again only once a fact it waits on moved:
      // not at once on the answer…
      expect(leadAsks()).toBeLessThanOrEqual(1 + moved);
      const [askedThen, movedThen] = [leadAsks(), moved];
      // …nor when a member joins: the deck moves, no fact the lead's size
      // waits on. The pass that asks for the impl passes the lead too.
      const impl = await d.addAgent({ role: "impl", team: d.pane(lead).team.teamId });
      await host().until("the tile door was asked for the impl", () => tileAsks(mark).includes(impl), 15_000);
      expect(leadAsks() - askedThen).toBeLessThanOrEqual(moved - movedThen);
      await host().until("the tile door answered for the impl", () => tileAsks(mark, true).includes(impl), 15_000);
      // The door's word: each size waits for the stage's measure. Nothing
      // was leased, nothing started.
      const answers = answersTo(host(), "arrangement_tile", mark);
      expect(answers).toEqual(answers.map(() => ({ kind: "notYet", missing: { kind: "area" } })));
      expect(callsOf(host(), "lifecycle_lease", mark)).toEqual([]);
      expect([d.slot(lead), d.slot(impl), d.launches(lead), d.launches(impl)]).toEqual(["none", "none", [], []]);

      d.runtime.stageMeasure.set(measured(d));
      await startedInItsTile(d, lead);
      await startedInItsTile(d, impl);
    } finally {
      for (const stop of stops) stop();
    }
  });

  it("gives the permit back when the size is not known right after the lease, and starts the pane in its tile's size once it is", async () => {
    const d = (deck = await startDeck(host(), { sizes: true }, { measured: false, lay: "tiles" }));
    d.runtime.stageMeasure.set(measured(d));
    const mark = host().tape.length;
    const leasing = host().hold({ reply: "lifecycle_lease" });
    await d.workspaceUp();
    const lead = await d.addAgent({ role: "lead" });
    await leasing.caught;
    // While the lease is out, the shell stands in no settled window's view:
    // the stage is measured, marked by none.
    d.runtime.stageMeasure.set({ ...measured(d), n: null });
    const leased = host().tape.length;
    leasing.release();
    const [reply] = answersTo(host(), "lifecycle_lease", mark);
    const permit = isJsonRecord(reply) && isJsonRecord(reply.answer) ? reply.answer.permit : null;
    if (typeof permit !== "number") throw new Error(`the lead was leased no permit: ${JSON.stringify(reply)}`);
    await host().until("the lead's permit went back", () => repliedTo(host(), "lifecycle_release", mark).some((args) => isJsonRecord(args) && args.permit === permit));
    // Asked again right after the lease, the door said the window: the lead
    // waits, nothing started.
    expect(answersTo(host(), "arrangement_tile", leased)).toContainEqual({ kind: "notYet", missing: { kind: "window" } });
    expect([d.slot(lead), d.launches(lead)]).toEqual(["none", []]);

    // The shell stands in the settled window's view again.
    d.runtime.stageMeasure.set(measured(d));
    await startedInItsTile(d, lead);
  });
});
