// @vitest-environment happy-dom
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDeepStrictEqual } from "node:util";
import { afterEach, describe, expect, it } from "vitest";
import { isJsonRecord } from "@keepdeck/plugin-api";
import type { WorkspaceRef } from "../../domain/workspaceInstance";
import { arrangementFrame, arrangementTile } from "../../ipc/arrangement";
import type { Frame } from "../../ipc/generated/arrangement/Frame";
import type { FrameAsk } from "../../ipc/generated/arrangement/FrameAsk";
import type { StageMeasure } from "../../ipc/generated/arrangement/StageMeasure";
import type { TeamShape } from "../../ipc/generated/arrangement/TeamShape";
import type { Grid } from "../../ipc/generated/terminal/Grid";
import type { StageArea } from "../../ipc/generated/terminal/StageArea";
import { tileAskOf, type StageFrame } from "../../presentation/stage/frameKey";
import { maximizedOn } from "../../presentation/stage/unhide";
import { boxOf, deckOnDisk, quitAfter, startDeck, type Deck } from "./deck";
import { afterMeasuresHeard, answersTo, callsOf, commandsHeard, commandsHeardById, outcomeOf, repliedTo, roundTrip, useHost } from "./host";
import { STUB_AGENT } from "./stubPlugin";
import { displayed, laid } from "./terminals";

/** The stage a scenario names: 800 × 500 px. */
const STAGE = { width: 800, height: 500 };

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

  /** The stage measured at `STAGE`, marked by the settled window the shell
   *  stands in the view of now — as the page's surface measures it. */
  const measured = (d: Deck): StageMeasure => ({ area: STAGE, n: d.runtime.windowPhase.inView(), dock: false });

  /** The pane each call of the tile door from `mark` on asked about, in
   *  their order — of those answered only, with `answered`. */
  const tileAsks = (mark: number, answered = false): unknown[] =>
    (answered ? repliedTo : callsOf)(host(), "arrangement_tile", mark).map((args) =>
      isJsonRecord(args) && isJsonRecord(args.ask) ? args.ask.pane : null,
    );

  /** The machine's first measures of `pane`'s size from `mark` on — once
   *  each command, in the order they came: the plan each is for, and the
   *  size inputs, as numbered, it was asked at. */
  const firstMeasures = (mark: number, pane: string): { plan: string; epoch: number }[] =>
    commandsHeardById(host(), "measure", mark).flatMap(({ cmd }) =>
      isJsonRecord(cmd) && isJsonRecord(cmd.target) && cmd.target.pane === pane && isJsonRecord(cmd.pass) && cmd.pass.kind === "before" && typeof cmd.epoch === "number"
        ? [{ plan: JSON.stringify(cmd.plan), epoch: cmd.epoch }]
        : [],
    );

  /** The grid the tile door gives `paneId`'s tile now, as the page asks it:
   *  in its team's frame, at the stage as last measured — the docked dock's
   *  column standing in its workspace, with `dock`. */
  async function doorGrid(d: Deck, paneId: string, dock = false): Promise<Grid> {
    const { workspaces, viewByWs } = d.runtime.deckStore.getSnapshot();
    const ws = workspaces.find((candidate) => candidate.panes.some((pane) => pane.id === paneId));
    if (!ws) throw new Error(`no workspace holds ${paneId}`);
    const answer = await arrangementTile(tileAskOf(ws, viewByWs[ws.id], d.pane(paneId), d.runtime.stageMeasure.current(), dock));
    if (answer.kind !== "answered" || answer.size.kind !== "ready") throw new Error(`the tile door gave no size: ${JSON.stringify(answer)}`);
    return answer.size.grid;
  }

  /** Wait for `paneId`'s program to say the size it started in, and check it
   *  is its tile's, never resized since. The door is asked once the program
   *  spoke: its launch was given a size, so every fact the door waits on is
   *  in by then — asked before, it may not be yet (a claim let go a moment
   *  ago need not have reached the arrangement's machine). */
  async function startedInItsTile(d: Deck, paneId: string, dock = false): Promise<void> {
    await host().until(`${paneId}'s program said the size it started in`, () => d.ptySize(paneId) !== null, 15_000);
    const grid = await doorGrid(d, paneId, dock);
    expect(d.ptySize(paneId)).toEqual({ grid, resized: 0 });
  }

  /** How much a program prints to fill more rows than any view of it
   *  holds. */
  const FILL = 20_000;
  /** What it prints after that: a line no echo of what was typed holds. */
  const FILLED = "Q".repeat(12);

  /** The view the page laid `paneId`'s terminal in last. */
  function viewOf(d: Deck, paneId: string): number | null {
    const session = d.session(paneId);
    const views = laid(host()).flatMap(({ terminals }) => terminals.filter((terminal) => terminal.session === session).map(({ view }) => view));
    return views.length > 0 ? views[views.length - 1] : null;
  }

  /** The grid the window's display draws `paneId`'s view at — its view's —
   *  once its program printed more rows than any view of it holds, so the
   *  view is drawn whole: what its view counts its tile in. A Frame holds
   *  no more rows than its terminal does: one drawn before is shorter. */
  async function viewGrid(d: Deck, paneId: string): Promise<Grid> {
    const mark = host().tape.length;
    await d.type(paneId, `fill ${FILL} x`);
    await d.type(paneId, `fill ${FILLED.length} ${FILLED[0]}`);
    let grid: Grid | null = null;
    await host().until(
      `${paneId}'s view showed what its program printed`,
      () => {
        const view = viewOf(d, paneId);
        const shown = displayed(host(), mark).flatMap((call) => (call.display === "show" && call.view === view && call.text.includes(FILLED) ? [call.grid] : []));
        grid = shown.length > 0 ? shown[shown.length - 1] : null;
        return grid !== null;
      },
      15_000,
    );
    if (grid === null) throw new Error(`${paneId}'s view was never shown`);
    return grid;
  }

  /** Check that `paneId`'s view, its tile laid, is drawn at the grid its
   *  program started in — the tile door's — and that the program heard no
   *  other size: the view sizes its terminal as it is, so nothing waits to
   *  reach the PTY. */
  async function shownInItsTile(d: Deck, paneId: string, dock = false): Promise<void> {
    const grid = await doorGrid(d, paneId, dock);
    expect(await viewGrid(d, paneId)).toEqual(grid);
    expect(d.ptySize(paneId)).toEqual({ grid, resized: 0 });
  }

  /** The roles a team's members take after its lead, in the order the
   *  catalog opens them. */
  const MEMBERS = [1, 2, 3, 4].flatMap((k) => ["impl", "reviewer", "tester", "analyst"].map((role) => `${role}-${k}`));

  /** A team of `count` stub agents — its lead first, then its members — in
   *  the deck's first workspace, or in `workspace`; each asked for, not yet
   *  up. */
  async function teamOf(d: Deck, count: number, workspace?: WorkspaceRef): Promise<string[]> {
    const lead = await d.addAgent({ role: "lead", workspace });
    const team = d.pane(lead).team.teamId;
    const members = [lead];
    for (const role of MEMBERS.slice(0, count - 1)) members.push(await d.addAgent({ role, team, workspace }));
    return members;
  }

  /** The team `paneId` is on, opened on the stage of its workspace `ws`. */
  async function enterTeamOf(d: Deck, ws: WorkspaceRef, paneId: string): Promise<void> {
    expect(await d.runtime.stageActions.enterTeam(ws.id, d.pane(paneId).team.teamId)).toEqual({ kind: "done" });
  }

  /** The stage measured at `area`, as `measured` measures it. */
  const measure = (d: Deck, area: StageArea) => d.runtime.stageMeasure.set({ ...measured(d), area });

  /** Quit the app once the deck on disk holds every one of `panes` bound
   *  to its conversation and their team open, and launch it again on the
   *  same home. */
  async function quitWhenSaved(d: Deck, panes: readonly string[]): Promise<void> {
    const sessions = await Promise.all(panes.map((paneId) => d.upAndBound(paneId)));
    const team = d.pane(panes[0]).team.teamId;
    await host().until("the deck is on disk, its team open", () => sessions.every((id) => deckOnDisk(host()).includes(id)) && deckOnDisk(host()).includes(`"teamOpen":"${team}"`), 15_000);
    d.dispose();
    deck = null;
    await host().relaunch("quit");
  }

  it("measures the stage marked by the settled window the shell stands in, and shows a tile's terminal in its hole's form at it — counted as the tile door counts it", async () => {
    const d = (deck = await startDeck(host(), { sizes: true }, { stage: STAGE, lay: "tiles" }));
    const phase = d.windowPhase();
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
    const mark = host().tape.length;
    await d.workspaceUp();
    const lead = await d.addAgent({ role: "lead" });
    await host().until("the tile door answered for the lead", () => tileAsks(mark, true).includes(lead), 15_000);
    // A member joins: the lead's tile in its team's frame moves, and the
    // arrangement's word after it. The pass that asks for the impl passes
    // the lead too.
    const impl = await d.addAgent({ role: "impl", team: d.pane(lead).team.teamId });
    await host().until("the tile door answered for the impl", () => tileAsks(mark, true).includes(impl), 15_000);
    await host().until("the machine took the newest facts and asks nothing", () => d.factsTaken() && d.settled(), 15_000);
    // The lead's size is asked again only once a fact it waits on moved:
    // for one plan, never twice on the same size inputs — not at once on
    // the answer, nor on a move of the deck its tile is not counted from;
    // a plan built anew is measured anew. Nor is the tile door asked for
    // it more often than the machine measured it.
    const measures = firstMeasures(mark, lead);
    expect(measures.length).toBeGreaterThan(0);
    const last = new Map<string, number>();
    const again = measures.filter(({ plan, epoch }) => {
      const before = last.get(plan);
      last.set(plan, epoch);
      return before !== undefined && epoch <= before;
    });
    expect(again, `asked again on the same facts: ${JSON.stringify(measures)}`).toEqual([]);
    expect(tileAsks(mark).filter((pane) => pane === lead).length).toBeLessThanOrEqual(measures.length);
    // The door's word: each size waits for the stage's measure. Nothing
    // was let in, nothing started.
    const answers = answersTo(host(), "arrangement_tile", mark);
    expect(answers).toEqual(answers.map(() => ({ kind: "notYet", missing: { kind: "area" } })));
    expect(afterMeasuresHeard(host(), mark)).toEqual([]);
    expect(commandsHeard(host(), "openPane", mark)).toEqual([]);
    expect(callsOf(host(), "pty_open", mark)).toEqual([]);
    expect([d.slot(lead), d.slot(impl), d.launches(lead), d.launches(impl)]).toEqual(["none", "none", [], []]);

    d.runtime.stageMeasure.set(measured(d));
    await startedInItsTile(d, lead);
    await startedInItsTile(d, impl);
  });

  /** The machine's second measure of a pane's size — the one under its
   *  permit — held on its way to the page, and every word of the machine's
   *  after it. */
  const secondMeasure = () => host().hold({ heard: '"pass":{"kind":"after"' });
  /** The second measure the page heard from `mark` on: its id. */
  const secondMeasureId = (mark: number) => {
    const after = afterMeasuresHeard(host(), mark);
    expect(after).toHaveLength(1);
    return after[0].id;
  };

  it("gives the permit back when the stage moves out of the settled window while the second measure is on its way, and starts the pane once, in its tile's size, once it is back", async () => {
    const d = (deck = await startDeck(host(), { sizes: true }, { measured: false, lay: "tiles" }));
    d.runtime.stageMeasure.set(measured(d));
    const mark = host().tape.length;
    const measuring = secondMeasure();
    await d.workspaceUp();
    const lead = await d.addAgent({ role: "lead" });
    await measuring.caught;
    const after = secondMeasureId(mark);
    // While it is on its way, the shell stands in no settled window's view:
    // the stage is measured, marked by none.
    d.runtime.stageMeasure.set({ ...measured(d), n: null });
    const lost = host().tape.length;
    measuring.release();
    // That measure is of a size no longer the pane's: answered stale, never
    // asked of the door. Measured again, the door says the window: the lead
    // waits, its permit given back, nothing opened.
    await host().until("the second measure answered", () => outcomeOf(host(), after, lost) !== undefined);
    expect(outcomeOf(host(), after, lost)).toMatchObject({ kind: "start", result: { kind: "stale" } });
    await host().until("measured again, the door found no size", () =>
      answersTo(host(), "arrangement_tile", lost).some((answer) => isDeepStrictEqual(answer, { kind: "notYet", missing: { kind: "window" } })),
    );
    await host().until("the machine took the permit back", () => d.settled());
    expect(callsOf(host(), "pty_open", mark)).toEqual([]);
    expect([d.slot(lead), d.launches(lead)]).toEqual(["none", []]);

    // The shell stands in the settled window's view again: one start, in
    // the size measured second.
    d.runtime.stageMeasure.set(measured(d));
    await startedInItsTile(d, lead);
    expect(callsOf(host(), "pty_open", mark)).toHaveLength(1);
    expect(d.launches(lead)).toHaveLength(1);
  });

  it("never opens a pane at a second size that comes back for a stage moved while it was measured — only at the size measured anew", async () => {
    const d = (deck = await startDeck(host(), { sizes: true }, { measured: false, lay: "tiles" }));
    d.runtime.stageMeasure.set(measured(d));
    const mark = host().tape.length;
    const measuring = secondMeasure();
    await d.workspaceUp();
    const lead = await d.addAgent({ role: "lead" });
    await measuring.caught;
    const before = await doorGrid(d, lead);
    const after = secondMeasureId(mark);
    // The second measure reaches the page, and the door's answer to it is
    // held: the stage grows while it is out.
    const answering = host().hold({ reply: "arrangement_tile" });
    const out = host().tape.length;
    measuring.release();
    await answering.caught;
    // The answer held is the second measure's: nothing else asked the door.
    expect(callsOf(host(), "arrangement_tile", out)).toHaveLength(1);
    d.runtime.stageMeasure.set({ ...measured(d), area: { width: STAGE.width + 240, height: STAGE.height + 160 } });
    answering.release();
    // Its size came back for a stage no longer there: answered stale.
    await host().until("the second measure answered", () => outcomeOf(host(), after, out) !== undefined);
    expect(outcomeOf(host(), after, out)).toMatchObject({ kind: "start", result: { kind: "stale" } });
    // Measured again for the stage as it stands, and opened once, at that.
    await startedInItsTile(d, lead);
    expect(d.ptySize(lead)?.grid).not.toEqual(before);
    expect(callsOf(host(), "pty_open", mark)).toHaveLength(1);
    expect(d.launches(lead)).toHaveLength(1);
  });

  it("starts an agent resumed before the display said its cell in its tile's size once it has, and its program hears no other size", async () => {
    const before = (deck = await startDeck(host(), {}, { stage: STAGE, lay: "tiles" }));
    const ws = await before.workspaceUp();
    const lead = await before.addAgent({ role: "lead" });
    await enterTeamOf(before, ws, lead);
    await before.upAndBound(lead);
    // The launches the home keeps, its first life's.
    const launched = before.launches(lead).length;
    await quitWhenSaved(before, [lead]);

    // As the app starts: the boot resumes the lead before the display says
    // its cell — the window's terminals are not claimed yet.
    const claiming = host().hold({ request: "term_claim" });
    const mark = host().tape.length;
    const d = (deck = await startDeck(host(), { sizes: true }, { stage: STAGE, lay: "tiles" }));
    // The door's word, once the stage is measured: the size waits for the
    // cell. No size was given, and nothing started.
    const waitsForCell = { kind: "notYet", missing: { kind: "cell" } };
    await host().until("the tile door said the lead's size waits for the cell", () => answersTo(host(), "arrangement_tile", mark).some((answer) => JSON.stringify(answer) === JSON.stringify(waitsForCell)), 15_000);
    expect(answersTo(host(), "arrangement_tile", mark).filter((answer) => isJsonRecord(answer) && answer.kind === "ready")).toEqual([]);
    expect([d.slot(lead), d.launches(lead).length]).toEqual(["none", launched]);

    claiming.release();
    await startedInItsTile(d, lead);
    await shownInItsTile(d, lead);
  });

  it("starts an agent resumed while the window still moves in its tile's size once it is settled, and not before", async () => {
    const before = (deck = await startDeck(host(), {}, { stage: STAGE, lay: "tiles" }));
    const ws = await before.workspaceUp();
    const lead = await before.addAgent({ role: "lead" });
    await enterTeamOf(before, ws, lead);
    await quitWhenSaved(before, [lead]);

    // As in the app, whose page is up before its window is settled: the
    // page has not heard that it is.
    const settling = host().hold({ heard: '"settled":true' });
    const mark = host().tape.length;
    const starting = startDeck(host(), { sizes: true }, { stage: STAGE, lay: "tiles" });
    const sizes = () => answersTo(host(), "arrangement_tile", mark);
    await host().until("the tile door answered for the lead", () => sizes().length > 0, 15_000);
    await roundTrip();
    // The door gave no size, and nothing started.
    expect(sizes()).toEqual(sizes().map(() => expect.objectContaining({ kind: "notYet" })));
    expect(callsOf(host(), "pty_open", mark)).toEqual([]);

    settling.release();
    const d = (deck = await starting);
    await startedInItsTile(d, lead);
  });

  it.each([
    { what: "one tile on the stage", stage: STAGE, count: 1 },
    { what: "three columns, each a third of the stage", stage: { width: 1000, height: 640 }, count: 9 },
  ])("starts each new agent in its tile's size — $what — and its program hears no other size once its tile is laid", async ({ stage, count }) => {
    const d = (deck = await startDeck(host(), { sizes: true }, { measured: false, lay: "tiles" }));
    const ws = await d.workspaceUp();
    // Asked for before the stage is measured: each starts once it is, its
    // team on no tile yet.
    const panes = await teamOf(d, count);
    measure(d, stage);
    for (const paneId of panes) await startedInItsTile(d, paneId);
    expect(laid(host())).toEqual([]);

    // Its tile laid: the first layout gives each terminal the size it
    // started in.
    await enterTeamOf(d, ws, panes[0]);
    for (const paneId of panes) await shownInItsTile(d, paneId);
  });

  it("starts an agent again in its tile's size after a quit, in the same window, and its program hears no other size", async () => {
    // Three columns, the last row's one tile across the stage.
    const stage = { width: 1000, height: 640 };
    const before = (deck = await startDeck(host(), {}, { stage, lay: "tiles" }));
    const ws = await before.workspaceUp();
    const panes = await teamOf(before, 7);
    await enterTeamOf(before, ws, panes[0]);
    await quitWhenSaved(before, panes);

    const d = (deck = await startDeck(host(), { sizes: true }, { stage, lay: "tiles" }));
    for (const paneId of panes) await startedInItsTile(d, paneId);
    for (const paneId of panes) await shownInItsTile(d, paneId);
  });

  it("starts sixteen agents on an 800 × 500 stage, none waiting for ever, each in its tile's size", async () => {
    const d = (deck = await startDeck(host(), { sizes: true }, { measured: false, lay: "tiles" }));
    const ws = await d.workspaceUp();
    const panes = await teamOf(d, 16);
    const mark = host().tape.length;
    measure(d, STAGE);
    for (const paneId of panes) await startedInItsTile(d, paneId);
    // Once the stage is measured, the door gives every tile its size.
    const answers = answersTo(host(), "arrangement_tile", mark);
    expect(answers.filter((answer) => !isJsonRecord(answer) || answer.kind !== "ready")).toEqual([]);

    // Each once, under a plan of its own, and then the page goes quiet.
    const up = (paneId: string) => d.launches(paneId).length === 1 && d.slot(paneId) === "live" && d.pane(paneId).session !== undefined;
    await host().until("every one up and bound, the machine settled on the newest facts", () => panes.every(up) && d.settled() && d.factsTaken(), 15_000);
    expect(commandsHeard(host(), "openPane", mark)).toHaveLength(panes.length);
    expect(panes.filter((paneId) => !d.holdsPlan(paneId))).toEqual([]);
    // The fact sets it sent, each newer than the last: changes close
    // together went as one set.
    const sets = callsOf(host(), "lifecycle_start_facts", mark);
    const seqs = sets.flatMap((args) => (isJsonRecord(args) && isJsonRecord(args.facts) && typeof args.facts.seq === "number" ? [args.facts.seq] : []));
    expect(seqs).toHaveLength(sets.length);
    expect(seqs.every((seq, at) => at === 0 || seq > seqs[at - 1])).toBe(true);
    // Settled, nothing moves: the deck stands saved, no set goes out and the
    // view is published no more, over a tenth of a second of round trips to
    // the machine — a loop slower than that is not seen. What was still on
    // its way when they began is let through, and they begin anew; a page that answers its own publish with another never lets them
    // pass, nor does one that answers a save with another change: its deck
    // hardly ever stands saved. A set said again by a timer is
    // startFacts.test.ts's.
    const asked = { kind: "closeWorkspace" as const, workspace: ws.id, consent: { stops: [], folders: [], tickets: [] } };
    let published = 0;
    const stop = d.runtime.orchestrator.subscribe(() => (published += 1));
    await host().until("a tenth of a second of round trips passes with nothing said", async () => {
      const from = host().tape.length;
      const revision = d.runtime.deckStore.revision();
      published = 0;
      const began = performance.now();
      while (performance.now() - began < 100) await d.preview(asked);
      const saves = callsOf(host(), "lifecycle_deck_saved");
      const told = saves[saves.length - 1];
      const saved = isJsonRecord(told) && told.revision === revision && d.runtime.deckStore.revision() === revision;
      return saved && published === 0 && callsOf(host(), "lifecycle_start_facts", from).length === 0 && commandsHeard(host(), "openPane", from).length === 0;
    });
    stop();

    await enterTeamOf(d, ws, panes[0]);
    for (const paneId of panes) await shownInItsTile(d, paneId);

    // Closed, each lets go of its plan with its process.
    const consent = await d.consentFor({ kind: "closeWorkspace", workspace: ws.id, consent: { stops: [], folders: [], tickets: [] } });
    expect((await d.runtime.orchestrator.close({ kind: "workspace", workspace: ws, consent })).kind).toBe("accepted");
    await host().until("the workspace closed, the machine settled", () => d.runtime.deckStore.getSnapshot().workspaces.length === 0 && d.settled(), 30_000);
    expect(panes.filter((paneId) => d.holdsPlan(paneId))).toEqual([]);
  });

  it("starts sixteen agents on tiles that hold no whole cell at the floor of one cell, shows none of their views, and resizes each once its tile holds one", async () => {
    // 400 × 160: each of the sixteen holes is 90.5 × 4 px — eleven columns,
    // and no whole row.
    const tiny = { width: 400, height: 160 };
    const d = (deck = await startDeck(host(), { sizes: true }, { measured: false, lay: "tiles" }));
    const ws = await d.workspaceUp();
    const panes = await teamOf(d, 16);
    measure(d, tiny);
    for (const paneId of panes) await startedInItsTile(d, paneId);
    for (const paneId of panes) expect(d.ptySize(paneId)?.grid).toEqual({ cols: 11, rows: 1 });

    // Laid on their tiles, none holds a whole cell: no view is shown, and no
    // terminal is resized. Once the stage holds a whole one, each view is
    // shown — first at its tile's grid — and its terminal takes that grid:
    // the one resize its program hears.
    const mark = host().tape.length;
    await enterTeamOf(d, ws, panes[0]);
    await host().until("their tiles are laid", () => laid(host(), mark).some(({ terminals }) => terminals.length === panes.length), 15_000);
    const views = panes.map((paneId) => viewOf(d, paneId));
    measure(d, STAGE);
    for (const paneId of panes) {
      const grid = await doorGrid(d, paneId);
      await host().until(`${paneId}'s program heard its tile's size`, () => d.ptySize(paneId)?.grid.cols === grid.cols && d.ptySize(paneId)?.grid.rows === grid.rows, 15_000);
      expect(d.ptySize(paneId)).toEqual({ grid, resized: 1 });
      // Each Frame its view was drawn since its tile was laid is its tile's:
      // as wide as its grid, and no taller — none drawn while its tile held
      // no whole cell.
      const view = viewOf(d, paneId);
      const shown = displayed(host(), mark).flatMap((call) => (call.display === "show" && call.view === view ? [call.grid] : []));
      expect(shown.filter((drawn) => drawn.cols !== grid.cols || drawn.rows > grid.rows)).toEqual([]);
      expect(await viewGrid(d, paneId)).toEqual(grid);
    }
    expect(panes.map((paneId) => viewOf(d, paneId))).toEqual(views);
  });

  it("starts a member the person adds while another is maximized in the maximize, at the stage's size, and its program hears no other size", async () => {
    const d = (deck = await startDeck(host(), { sizes: true }, { stage: STAGE, lay: "tiles" }));
    const ws = await d.workspaceUp();
    const [lead, impl] = await teamOf(d, 2);
    await d.upAndBound(lead);
    await d.upAndBound(impl);
    await enterTeamOf(d, ws, lead);
    expect(await d.runtime.stageActions.flipMaximized(ws.id, lead)).toEqual({ kind: "done" });
    // The size of the stage, as the maximize gives it.
    const stageGrid = await doorGrid(d, lead);

    const member = await d.addAgent({ role: "impl-2", team: d.pane(lead).team.teamId, asker: "user" });
    // Its first size is read off the view it lands in — itself in the
    // maximize — written with it in one step: the stage's.
    await startedInItsTile(d, member);
    expect(d.ptySize(member)?.grid).toEqual(stageGrid);
    expect(d.runtime.deckStore.getSnapshot().viewByWs[ws.id]).toMatchObject({ focus: [member], select: member });
    // Laid in the maximize, its view is drawn at that size: its program
    // hears no other.
    await shownInItsTile(d, member);
  });

  it("shows a member minimized under a maximize in the maximize when the person asks for it, and its program hears one resize, to the stage's size", async () => {
    const d = (deck = await startDeck(host(), { sizes: true }, { stage: STAGE, lay: "tiles" }));
    const ws = await d.workspaceUp();
    const [lead, impl, other] = await teamOf(d, 3);
    for (const paneId of [lead, impl, other]) await d.upAndBound(paneId);
    await enterTeamOf(d, ws, lead);
    await startedInItsTile(d, impl);
    // The impl minimized, the lead maximized over the other.
    expect(await d.runtime.stageActions.minimize(ws.id, impl)).toEqual({ kind: "done" });
    expect(await d.runtime.stageActions.flipMaximized(ws.id, lead)).toEqual({ kind: "done" });
    const stageGrid = await doorGrid(d, lead);

    // The tray chip's one action: the person's "show".
    d.runtime.application.showPane(ws.id, impl);
    await host().until("the impl is shown, in the maximize", () => {
      const view = d.runtime.deckStore.getSnapshot().viewByWs[ws.id];
      return view?.select === impl && view.focus?.includes(impl) === true;
    });
    // On loan to the maximize: it keeps the reason it was hidden by.
    expect(d.runtime.deckStore.getSnapshot().viewByWs[ws.id]?.minimized).toEqual([impl]);
    // Its first layout there gives its terminal the stage's size: the one
    // resize its program hears.
    await host().until("the impl's program heard the stage's size", () => d.ptySize(impl)?.grid.cols === stageGrid.cols && d.ptySize(impl)?.grid.rows === stageGrid.rows, 15_000);
    expect(d.ptySize(impl)).toEqual({ grid: stageGrid, resized: 1 });
    expect(await viewGrid(d, impl)).toEqual(stageGrid);
  });

  it("puts a member shown into a maximize back on the shelf when the maximize ends — unless the person kept it on the stage", async () => {
    const d = (deck = await startDeck(host()));
    const ws = await d.workspaceUp();
    const [lead, impl, other] = await teamOf(d, 3);
    for (const paneId of [lead, impl, other]) await d.upAndBound(paneId);
    await enterTeamOf(d, ws, lead);
    const stage = d.runtime.stageActions;
    const view = () => d.runtime.deckStore.getSnapshot().viewByWs[ws.id];
    const done = { kind: "done" } as const;
    /** The impl minimized, the lead maximized over the other, and the
     *  impl's chip shown: on loan to the maximize, selected. */
    const onLoan = async () => {
      expect(await stage.flipMaximized(ws.id, lead)).toEqual(done);
      expect(await stage.show(ws.id, impl)).toEqual(done);
      expect(view()).toMatchObject({ focus: [impl], minimized: [impl], select: impl });
    };
    expect(await stage.minimize(ws.id, impl)).toEqual(done);

    // The maximize ended: back on the shelf for its reason, the selection
    // on the first member on the grid.
    await onLoan();
    expect(await stage.flipMaximized(ws.id, impl)).toEqual(done);
    expect(view()?.focus).toBeUndefined();
    expect(view()).toMatchObject({ minimized: [impl], select: lead });

    // Kept: its reason off, so the maximize's end leaves it on the grid.
    await onLoan();
    expect(await stage.keep(ws.id, impl)).toEqual(done);
    expect(view()?.minimized).toBeUndefined();
    expect(await stage.flipMaximized(ws.id, impl)).toEqual(done);
    expect(view()?.focus).toBeUndefined();
    expect(view()?.minimized).toBeUndefined();
    expect(view()?.select).toBe(impl);
  });

  it("keeps a member on loan standing alone on its grid on the stage when another comes beside it — shown by the person, added by an agent or by the person — in no maximize", async () => {
    const d = (deck = await startDeck(host()));
    const ws = await d.workspaceUp();
    const [lead, impl, other] = await teamOf(d, 3);
    for (const paneId of [lead, impl, other]) await d.upAndBound(paneId);
    await enterTeamOf(d, ws, lead);
    const team = d.pane(lead).team.teamId;
    const stage = d.runtime.stageActions;
    const view = () => d.runtime.deckStore.getSnapshot().viewByWs[ws.id];
    const done = { kind: "done" } as const;
    /** `holder`, minimized, shown into `by`'s maximize, then `others`
     *  minimized: on loan, alone on its grid — a plain tile, its maximize
     *  masked. */
    const aloneOnLoan = async (holder: string, by: string, others: readonly string[]) => {
      expect(await stage.flipMaximized(ws.id, by)).toEqual(done);
      expect(await stage.show(ws.id, holder)).toEqual(done);
      for (const paneId of others) expect(await stage.minimize(ws.id, paneId)).toEqual(done);
      expect(view()?.focus).toEqual([holder]);
      expect(view()?.minimized).toContain(holder);
      expect(maximizedOn(d.runtime.deckStore.getSnapshot(), ws.id, team)).toBeNull();
    };

    // The person shows another: both on the grid, the one shown selected.
    expect(await stage.minimize(ws.id, impl)).toEqual(done);
    await aloneOnLoan(impl, lead, [lead, other]);
    expect(await stage.show(ws.id, other)).toEqual(done);
    expect(view()?.focus).toBeUndefined();
    expect(view()).toMatchObject({ minimized: [lead], select: other });

    // An agent adds a member: it stands beside, and the selection stays on
    // the one alone the person saw selected, whatever the deck stored.
    await aloneOnLoan(lead, impl, [impl, other]);
    const byAgent = await d.addAgent({ role: "tester-1", team, asker: "agent" });
    await d.upAndBound(byAgent);
    expect(view()?.focus).toBeUndefined();
    expect(view()?.minimized).toEqual([impl, other]);
    expect(view()?.select).toBe(lead);

    // The person adds a member: it is shown in its place, and selected.
    await aloneOnLoan(impl, lead, [lead, byAgent]);
    const byPerson = await d.addAgent({ role: "analyst-1", team, asker: "user" });
    await d.upAndBound(byPerson);
    expect(view()?.focus).toBeUndefined();
    expect(view()).toMatchObject({ minimized: [other, lead, byAgent], select: byPerson });
  });

  it("starts an agent of a workspace not on screen beside its own workspace's dock column, and its program hears no other size once its workspace is shown", async () => {
    const d = (deck = await startDeck(host(), { sizes: true, dockTab: true }, { stage: STAGE, lay: "tiles" }));
    const one = await d.workspaceUp();
    const two = await d.anotherWorkspace("two", host().trees);
    /** `ws` put on screen, and the stage measured there: beside its dock's
     *  column, with `dock`. */
    const onScreen = async (ws: WorkspaceRef, dock: boolean) => {
      d.runtime.deckStore.dispatch({ type: "selectWorkspace", id: ws.id });
      await host().until(`${ws.id} is on screen, its stage measured`, () => d.runtime.deckStore.getSnapshot().activeId === ws.id && d.runtime.stageMeasure.current()?.dock === dock);
    };
    // The lead of the second workspace up and stopped while no dock stands
    // there.
    await onScreen(two, false);
    const [lead] = await teamOf(d, 1, two);
    await enterTeamOf(d, two, lead);
    await d.upAndBound(lead);
    const first = d.session(lead);
    expect(await d.runtime.orchestrator.suspend(two.id, lead)).toMatchObject({ kind: "suspending" });
    await host().until("the lead is suspended", () => d.phase(lead) === "suspended" && d.settled(), 15_000);
    // Its dock opened: its column stands beside the stage there.
    d.runtime.deckStore.dispatch({ type: "toggleDock", wsId: two.id });
    await host().until("the stage is measured beside the dock", () => d.runtime.stageMeasure.current()?.dock === true);

    // On screen now: the first workspace, with no dock. The lead asked back
    // starts in its tile's size in its own workspace — beside its dock.
    await onScreen(one, false);
    expect(await d.runtime.orchestrator.resume(two.id, lead)).toMatchObject({ kind: "resuming" });
    await host().until("the lead runs again", () => d.session(lead) !== null && d.session(lead) !== first, 15_000);
    await startedInItsTile(d, lead, true);

    // Its workspace shown: the first layout gives its terminal the size it
    // started in.
    await onScreen(two, true);
    await shownInItsTile(d, lead, true);
  });
});

/**
 * A team's shape, end to end on the app itself: the person's shape of a
 * team, kept in the shapes' file the arrangement's machine reads as the app
 * starts; and a fork, told to the machine in the step that seats it, which
 * stands right after its source even when the machine first hears it among
 * the members of a page that reloaded — or of the app launched again after
 * a crash between the deck's write and the shape's; and the shape's items
 * of a team's ⋯, asked of the machine as the ⋯ asks them, each ending with
 * the frame of the shape it made in. What is waited for is the program's
 * own word: the machine's snapshot as the page hears it, once the machine
 * read its file and took the page's deck, the revision of the deck the page
 * told the machine is on disk, the outcome of an item, and the frame door's
 * answer.
 */
describe("a team's shape, on the host", () => {
  const host = useHost();
  let deck: Deck | null = null;

  afterEach(() => {
    deck?.dispose();
    deck = null;
  });

  /** The shapes' file in the app's home. */
  const shapesPath = () => join(host().home, "arrangements.json");

  /** A team of three: its lead, then two more, in the deck's order. */
  interface Team {
    team: string;
    lead: string;
    top: string;
    bottom: string;
  }

  /** The shapes' file as a build of its first format writes it, keeping
   *  the person's shape of `team`: the lead alone at the left, three fifths
   *  of the width, and the other two at the right, one over the other,
   *  evenly — `[lead | (top / bottom)]`. */
  function shapesFile({ team, lead, top, bottom }: Team): string {
    const leaf = (pane: string) => ({ kind: "leaf", pane });
    const right = { kind: "split", axis: "down", parts: [{ weight: 1, tree: leaf(top) }, { weight: 1, tree: leaf(bottom) }] };
    const shape = { kind: "split", axis: "across", parts: [{ weight: 3, tree: leaf(lead) }, { weight: 2, tree: right }] };
    return JSON.stringify({ version: 1, teams: { [team]: { v: 1, shape } }, arrivals: {} });
  }

  /** The places `team`'s row in the shapes' file `file` keeps, in its
   *  tree's order. */
  function placesOnDisk(file: unknown, team: string): unknown[] {
    const leaves = (tree: unknown): unknown[] => {
      if (!isJsonRecord(tree)) return [];
      if (tree.kind === "leaf") return [tree.pane];
      const parts: unknown = tree.parts;
      return Array.isArray(parts) ? parts.flatMap((part: unknown) => (isJsonRecord(part) ? leaves(part.tree) : [])) : [];
    };
    const teams = isJsonRecord(file) ? file.teams : null;
    const row = isJsonRecord(teams) ? teams[team] : null;
    return isJsonRecord(row) ? leaves(row.shape) : [];
  }

  /** `team`'s shape as the machine's snapshot says it, heard by `d`'s page
   *  once the machine read its file and took the page's deck. */
  async function shapeOf(d: Deck, team: string) {
    const snapshot = await d.arrangement();
    return snapshot.teams.find((shape) => shape.team === team) ?? null;
  }

  /** An item of a team's ⋯ that can be chosen now. */
  const OPEN = { kind: "open" } as const;
  /** Undo, as a team with no step offers it. */
  const NOTHING_TO_UNDO = { kind: "refused", refusal: { kind: "nothingToUndo" } } as const;
  const DONE = { kind: "done" } as const;

  /** The snapshot's word on `team` arranged with its members at `places`,
   *  in its tree's order: its lead at the head, the even grid and lead +
   *  others offered, nothing to undo. */
  function arrangedShape({ team, lead }: Team, places: string[]): TeamShape {
    return { team, custom: true, places, lead, offers: { even: OPEN, leadOthers: OPEN, undo: NOTHING_TO_UNDO }, undo: null };
  }

  /** A team of three stub agents up and bound; the app quit once the deck
   *  on disk holds them, and launched again with the shapes' file keeping
   *  the person's shape of the team — put there as a build writes it: the
   *  page offers no way to make one yet. The deck started on it, and the
   *  team. */
  async function arrangedTeam(): Promise<{ d: Deck; team: Team }> {
    const { team, lead, top, bottom } = await quitAfter(
      host(),
      async (d) => {
        await d.workspaceUp();
        const lead = await d.addAgent({ role: "lead" });
        const teamId = d.pane(lead).team.teamId;
        const top = await d.addAgent({ role: "impl-1", team: teamId });
        const bottom = await d.addAgent({ role: "impl-2", team: teamId });
        const bound = await Promise.all([lead, top, bottom].map((paneId) => d.upAndBound(paneId)));
        return { team: teamId, lead, top, bottom, sessions: bound };
      },
      (onDisk, made) => made.sessions.every((session) => onDisk.includes(session)),
      (made) => writeFileSync(shapesPath(), shapesFile(made)),
    );
    const d = (deck = await startDeck(host(), {}, { stage: STAGE }));
    return { d, team: { team, lead, top, bottom } };
  }

  /** The conversation of `team`'s `top` forked onto the team, as an agent
   *  asks for it, while every message of the team's members is held before
   *  it reaches the app: the fork's pane, once it is up and bound, its
   *  operation over, and the page told the lifecycle that the deck holding
   *  it is on disk — the arrangement told of its arrival in the step that
   *  seated it, and nothing of the team's members since. */
  async function forked(d: Deck, { team, top }: Team): Promise<string> {
    const sessionId = await d.upAndBound(top);
    const mark = host().tape.length;
    const rosters = host().hold({ request: "arrangement_feed", carrying: '"kind":"roster"' });
    let rosterHeld = false;
    void rosters.caught.then(() => (rosterHeld = true));
    const asked = await d.runtime.orchestrator.forkSession(d.workspace().id, { agent: STUB_AGENT, sessionId, cwd: host().work }, { role: "impl-3", team, asker: "agent" });
    if (asked.kind !== "accepted") throw new Error(`no fork: ${JSON.stringify(asked)}`);
    const fork = asked.minted.panes[0];
    if (!fork) throw new Error("the fork minted no pane");
    await host().until("the team's members with the fork were sent, and held", () => rosterHeld, 15_000);
    await d.upAndBound(fork);
    // The fork is over, nothing of it owed: a launch after a crash finds it
    // done, and takes nothing of it back.
    await host().until("the fork is over, nothing of it owed", () => d.over(mark), 15_000);
    await d.deckSaved();
    // The step that seated it told the machine the fork stands after its
    // source, and the machine answered once that was on disk.
    expect(callsOf(host(), "arrangement_feed", mark)).toContainEqual({ message: { kind: "arrived", team, pane: fork, after: top } });
    expect(answersTo(host(), "arrangement_feed", mark)).toContainEqual({ kind: "arrived", arrival: { kind: "saved" } });
    return fork;
  }

  /** The frame the stage shows of the open team of `d`'s workspace, as the
   *  page holds it now — with the ask it answers: the key it is held by. */
  function shownNow(d: Deck): StageFrame | null {
    const ws = d.workspace();
    return d.runtime.stageFrames.of(ws, d.runtime.deckStore.getSnapshot().viewByWs[ws.id]);
  }

  /** The frame the frame door lays `ask` in now. */
  async function doorFrame(ask: FrameAsk): Promise<Frame> {
    const answer = await arrangementFrame([ask]);
    const frame = answer.kind === "framed" ? answer.framed.frames[0] : undefined;
    if (frame === undefined) throw new Error(`the frame door laid no frame: ${JSON.stringify(answer)}`);
    return frame;
  }

  /** `team`'s shape once the page heard the machine's snapshot say other
   *  than `was` of it. The machine publishes the state an intent made
   *  before it answers the intent, but tells the page's channel on a task
   *  of its own: the page may hear the snapshot after the answer. */
  async function shapeMovedFrom(d: Deck, team: string, was: TeamShape | null): Promise<TeamShape | null> {
    const heard = () => d.runtime.arrangementFeed.snapshot()?.teams.find((shape) => shape.team === team) ?? null;
    await host().until(`the page heard the machine's snapshot of ${team}'s shape move`, () => !isDeepStrictEqual(heard(), was), 15_000);
    return heard();
  }

  it("lays a team as lead + others from the crumb's ⋯ with the frame of the new shape in by the item's end, though the view stays as it was; takes it back with Undo — the maximize ended, the even grid again — and then has nothing to undo, writing nothing", async () => {
    const d = (deck = await startDeck(host(), {}, { stage: STAGE }));
    const ws = await d.workspaceUp();
    const lead = await d.addAgent({ role: "lead" });
    const team = d.pane(lead).team.teamId;
    const top = await d.addAgent({ role: "impl-1", team });
    const bottom = await d.addAgent({ role: "impl-2", team });
    await Promise.all([lead, top, bottom].map((paneId) => d.upAndBound(paneId)));
    // Nothing of the team owed: no command of it lands on the deck while
    // the scenario reads it.
    await host().until("the team is up, nothing of it owed", () => d.settled(), 15_000);
    expect(await d.runtime.stageActions.enterTeam(ws.id, team)).toEqual(DONE);
    await host().until("the frame of the open team is in", () => shownNow(d) !== null, 15_000);

    // The team in the even grid, shown with no maximize, and the frame the
    // stage shows it in.
    const even: TeamShape = {
      team,
      custom: false,
      places: [lead, top, bottom],
      lead,
      offers: { even: { kind: "refused", refusal: { kind: "alreadyEven" } }, leadOthers: OPEN, undo: NOTHING_TO_UNDO },
      undo: null,
    };
    expect(await shapeOf(d, team)).toEqual(even);
    const evenFrame = shownNow(d);
    if (evenFrame === null) throw new Error("no frame of the open team");
    expect(evenFrame.ask.view).toEqual({ hidden: [], maximized: null });
    expect(evenFrame.frame).toEqual(await doorFrame(evenFrame.ask));

    // Lead + others from the crumb's ⋯. The view stays as it was — the
    // same key — and the frame of the new shape is in by the item's end.
    const leadOthers = await d.runtime.stageActions.shape(ws.id, team, { intent: { kind: "leadOthers" }, asker: "crumb" });
    const laidOut = shownNow(d);
    expect(leadOthers).toEqual({ kind: "done", outcome: { kind: "applied", step: { kind: "leadOthers", lead } } });
    expect(laidOut?.ask).toEqual(evenFrame.ask);
    expect(laidOut?.frame).toEqual(await doorFrame(evenFrame.ask));
    expect(laidOut?.frame).not.toEqual(evenFrame.frame);
    // The lead's tile wider than each other's, at the stage measured.
    const widths = new Map(laidOut?.frame.tiles.map(({ pane, hole }) => [pane, boxOf(hole, STAGE).width]));
    expect(widths.get(lead)).toBeGreaterThan(Math.max(widths.get(top) ?? Infinity, widths.get(bottom) ?? Infinity));
    const arranged = await shapeMovedFrom(d, team, even);
    expect(arranged).toEqual({ ...even, custom: true, offers: { even: OPEN, leadOthers: OPEN, undo: OPEN }, undo: { kind: "leadOthers", lead } });

    // Undo from the crumb's ⋯, the lead maximized: the maximize ended, and
    // the even grid again, in the frame the team was shown in at first.
    expect(await d.runtime.stageActions.flipMaximized(ws.id, lead)).toEqual(DONE);
    expect(shownNow(d)?.ask.view.maximized).toBe(lead);
    const undone = await d.runtime.stageActions.shape(ws.id, team, { intent: { kind: "undo" }, asker: "crumb" });
    const takenBack = shownNow(d);
    expect(undone).toEqual({ kind: "done", outcome: { kind: "undone", unhide: [] } });
    expect(takenBack?.ask.view.maximized).toBeNull();
    expect(takenBack).toEqual(evenFrame);
    expect(await shapeMovedFrom(d, team, arranged)).toEqual(even);

    // Undo again: nothing to undo, and nothing written — the deck and the
    // frame as they were. The deck's own journal first: its flush answered
    // later is a revision of its own, not the item's.
    await host().until("the deck's journal is flushed", () => d.runtime.deckStore.getSnapshot().journal.tail.length === 0, 15_000);
    const revision = d.runtime.deckStore.revision();
    const again = await d.runtime.stageActions.shape(ws.id, team, { intent: { kind: "undo" }, asker: "crumb" });
    expect(again).toEqual({ kind: "refused", refusal: { kind: "nothingToUndo" } });
    expect(d.runtime.deckStore.revision()).toBe(revision);
    expect(shownNow(d)).toBe(takenBack);
  });

  it("Focus gives the selected agent the wide tile and the keyboard, preserving the team lead and the previous layout for Undo", async () => {
    const { d, team: { team, lead, top, bottom } } = await arrangedTeam();
    await host().until("the restored team has settled", () => d.settled(), 15_000);
    const ws = d.workspace().id;
    const before = await shapeOf(d, team);
    expect(await d.runtime.stageActions.show(ws, bottom)).toEqual(DONE);
    const original = shownNow(d);

    await d.runtime.paneViewActions.shapeTeam(ws, team, { asker: "crumb", intent: { kind: "leadOthers" } });

    expect(d.runtime.paneInputFocus.getSnapshot().paneId).toBe(bottom);
    expect(d.runtime.deckStore.getSnapshot().viewByWs[ws]?.select).toBe(bottom);
    expect(await shapeMovedFrom(d, team, before)).toMatchObject({
      lead,
      places: [bottom, lead, top],
      undo: { kind: "leadOthers", lead: bottom },
    });
    const widths = new Map(shownNow(d)?.frame.tiles.map(({ pane, hole }) => [pane, boxOf(hole, STAGE).width]));
    expect(widths.get(bottom)).toBeGreaterThan(Math.max(widths.get(lead) ?? Infinity, widths.get(top) ?? Infinity));

    // Show the minimized pane inside a maximize, then repeat Focus. Its
    // tile is already wide, but it must stay visible as the maximize ends.
    expect(await d.runtime.stageActions.minimize(ws, bottom)).toEqual(DONE);
    expect(await d.runtime.stageActions.flipMaximized(ws, lead)).toEqual(DONE);
    expect(await d.runtime.stageActions.show(ws, bottom)).toEqual(DONE);
    expect(shownNow(d)?.ask.view.maximized).toBe(bottom);
    await d.runtime.paneViewActions.shapeTeam(ws, team, { asker: "crumb", intent: { kind: "leadOthers" } });
    expect(shownNow(d)?.ask.view).toEqual({ hidden: [], maximized: null });
    expect(d.runtime.deckStore.getSnapshot().viewByWs[ws]?.select).toBe(bottom);

    await d.runtime.paneViewActions.shapeTeam(ws, team, { asker: "crumb", intent: { kind: "undo" } });
    expect(shownNow(d)).toEqual(original);
  });

  it("keeps the person's shape of a team through the app's launches: read from the shapes' file as the app starts, and again after a quit", async () => {
    const { d, team } = await arrangedTeam();
    const arranged = arrangedShape(team, [team.lead, team.top, team.bottom]);
    expect(await shapeOf(d, team.team)).toEqual(arranged);

    d.dispose();
    deck = null;
    await host().relaunch("quit");
    const again = (deck = await startDeck(host()));
    expect(await shapeOf(again, team.team)).toEqual(arranged);
  });

  it("stands a fork right after its source when the page reloads before the machine heard the fork among the team's members", async () => {
    const { d, team } = await arrangedTeam();
    const fork = await forked(d, team);

    // The page reloads over the same app: the machine first hears the
    // fork among the members of the new page's deck.
    d.dispose();
    deck = null;
    const reloaded = (deck = await startDeck(host()));
    expect(await shapeOf(reloaded, team.team)).toEqual(arrangedShape(team, [team.lead, team.top, fork, team.bottom]));
  });

  it("stands a fork right after its source when the app crashed once the deck holding the fork was on disk, before the machine heard the fork among the team's members", async () => {
    const { d, team } = await arrangedTeam();
    const fork = await forked(d, team);

    d.dispose();
    deck = null;
    let left = { deck: "", shapes: "" };
    await host().relaunch("crash", () => {
      left = { deck: deckOnDisk(host()), shapes: readFileSync(shapesPath(), "utf8") };
    });
    // What the crash left on disk: the deck holds the fork; the shapes'
    // file its arrival, and not its place.
    expect(left.deck).toContain(`"id":"${fork}"`);
    const shapes: unknown = JSON.parse(left.shapes);
    expect(placesOnDisk(shapes, team.team)).toEqual([team.lead, team.top, team.bottom]);
    expect(isJsonRecord(shapes) ? shapes.arrivals : null).toEqual({ [team.team]: { [fork]: team.top } });

    const again = (deck = await startDeck(host()));
    expect(await shapeOf(again, team.team)).toEqual(arrangedShape(team, [team.lead, team.top, fork, team.bottom]));
  });
});
