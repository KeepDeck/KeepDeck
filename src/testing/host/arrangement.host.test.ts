// @vitest-environment happy-dom
import { afterEach, describe, expect, it } from "vitest";
import { isJsonRecord } from "@keepdeck/plugin-api";
import type { WorkspaceRef } from "../../domain/workspaceInstance";
import { arrangementTile } from "../../ipc/arrangement";
import type { StageMeasure } from "../../ipc/generated/arrangement/StageMeasure";
import type { Grid } from "../../ipc/generated/terminal/Grid";
import type { StageArea } from "../../ipc/generated/terminal/StageArea";
import { tileAskOf } from "../../presentation/stage/frameKey";
import { deckOnDisk, startDeck, type Deck } from "./deck";
import { answersTo, callsOf, repliedTo, useHost } from "./host";
import { displayed, laid } from "./terminals";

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

    await enterTeamOf(d, ws, panes[0]);
    for (const paneId of panes) await shownInItsTile(d, paneId);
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
    expect(await d.runtime.stageActions.flipMinimized(ws.id, impl)).toEqual({ kind: "done" });
    expect(await d.runtime.stageActions.flipMaximized(ws.id, lead)).toEqual({ kind: "done" });
    const stageGrid = await doorGrid(d, lead);

    // The tray chip's one action: the person's "show".
    d.runtime.application.showPane(ws.id, impl);
    await host().until("the impl is shown, in the maximize", () => {
      const view = d.runtime.deckStore.getSnapshot().viewByWs[ws.id];
      return view?.select === impl && view.focus?.includes(impl) === true;
    });
    expect(d.runtime.deckStore.getSnapshot().viewByWs[ws.id]?.minimized ?? []).toEqual([]);
    // Its first layout there gives its terminal the stage's size: the one
    // resize its program hears.
    await host().until("the impl's program heard the stage's size", () => d.ptySize(impl)?.grid.cols === stageGrid.cols && d.ptySize(impl)?.grid.rows === stageGrid.rows, 15_000);
    expect(d.ptySize(impl)).toEqual({ grid: stageGrid, resized: 1 });
    expect(await viewGrid(d, impl)).toEqual(stageGrid);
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
