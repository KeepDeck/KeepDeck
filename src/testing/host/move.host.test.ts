// @vitest-environment happy-dom
import { afterEach, describe, expect, it } from "vitest";
import type { MoveGestureAsk, PinnedGesture, PinnedMove } from "../../app/stageGesture";
import type { BoxRect } from "../../ipc/generated/arrangement/BoxRect";
import type { Frame } from "../../ipc/generated/arrangement/Frame";
import type { Landed } from "../../ipc/generated/arrangement/Landed";
import type { TeamShape } from "../../ipc/generated/arrangement/TeamShape";
import type { Zones } from "../../ipc/generated/arrangement/Zones";
import type { ZonesAsk } from "../../ipc/generated/arrangement/ZonesAsk";
import type { Grid } from "../../ipc/generated/terminal/Grid";
import { moveAim, type MoveAim } from "../../presentation/stage/dropZones";
import type { StageFrame } from "../../presentation/stage/frameKey";
import { boundaryStyle, tileStyle } from "../../presentation/stage/stageCss";
import { startDeck, type Deck, type PtySaid } from "./deck";
import { answersTo, callsOf, useHost } from "./host";
import { boxesAt, flushed, gridsOf, pictureOf, resizesFrom, saidAt, shapeMovedFrom, shapeOf, shownNow, WIDE } from "./stage";
import { laid } from "./terminals";

const DONE = { kind: "done" } as const;

/** `picture` as a move's press's picture — failing at once if it is a
 * divider's or a corner's. */
function movePicture(picture: PinnedGesture): PinnedMove {
  if (picture.kind !== "move") throw new Error(`a ${picture.kind}'s picture pinned where a tile's header was pressed`);
  return picture;
}

/** Each tile of `frame` as the page's styles draw it on the stage `WIDE`,
 * in px of the grid's box — its sides read off the CSS the stage writes
 * for it (`tileStyle` over the lines `boundaryStyle` writes), by its pane. */
function drawn(frame: Frame): Map<string, BoxRect> {
  const boxes = boxesAt(
    frame.tiles.map((tile) => [tile.pane, tileStyle(tile)]),
    boundaryStyle(frame),
    WIDE,
  );
  return new Map([...boxes].map(([pane, [left, top, width, height]]) => [pane, { left, top, right: left + width, bottom: top + height }]));
}

/** `rect` of `what` where `want` is, each side to a millionth of a px. */
function expectAt(rect: BoxRect | undefined, want: BoxRect | undefined, what: string): void {
  if (rect === undefined || want === undefined) throw new Error(`no rectangle of ${what}`);
  for (const side of ["left", "top", "right", "bottom"] as const) expect(rect[side], `${what}'s ${side}`).toBeCloseTo(want[side], 6);
}

/** How much of the stage `rect` covers, px². */
const areaOf = (rect: BoxRect): number => Math.max(0, rect.right - rect.left) * Math.max(0, rect.bottom - rect.top);

/** How much of the stage `a` and `b` both cover, px². */
const overlapOf = (a: BoxRect, b: BoxRect): number =>
  areaOf({ left: Math.max(a.left, b.left), top: Math.max(a.top, b.top), right: Math.min(a.right, b.right), bottom: Math.min(a.bottom, b.bottom) });

/** That the zones of `zones`' target `pane` cover the tile the stage draws
 * for it, `tile`, and nothing else: each inside it, no two over each other,
 * all of them as much of the stage as it. */
function expectCovered(zones: Zones, pane: string, tile: BoxRect | undefined): void {
  if (tile === undefined) throw new Error(`no tile of ${pane} drawn`);
  const target = zones.targets.find((candidate) => candidate.pane === pane);
  if (target === undefined) throw new Error(`no zones of ${pane}`);
  expectAt(target.tile, tile, `${pane}'s tile`);
  const rects = target.zones.flatMap((zone) => zone.rects);
  for (const rect of rects) expect(areaOf(rect) - overlapOf(rect, tile), `a zone of ${pane} off its tile: ${JSON.stringify(rect)}`).toBeCloseTo(0, 6);
  rects.forEach((rect, at) => {
    for (const other of rects.slice(at + 1)) expect(overlapOf(rect, other), `two zones of ${pane} over each other`).toBeCloseTo(0, 6);
  });
  expect(rects.reduce((sum, rect) => sum + areaOf(rect), 0), `${pane}'s zones' area`).toBeCloseTo(areaOf(tile), 3);
}

/** Where a pointer at `point` aims the move `zones` lays, `point` in px of
 * the grid's box: the box at the viewport's corner, nothing over it. */
const aimAt = (zones: Zones, point: { x: number; y: number }): MoveAim | null => moveAim(zones, point, { left: 0, top: 0 }, []);

/** The middle of `rect`. */
function middleOf(rect: BoxRect | undefined): { x: number; y: number } {
  if (rect === undefined) throw new Error("no rectangle to aim at");
  return { x: (rect.left + rect.right) / 2, y: (rect.top + rect.bottom) / 2 };
}

/** The tiles a release `aim`ed so lays anew, by their pane — failing at
 * once if it lays none. */
function landedBy(aim: MoveAim | null): Map<string, Landed> {
  if (aim?.lands.kind !== "moves") throw new Error(`a release that lays no tile anew: ${JSON.stringify(aim)}`);
  return new Map(aim.lands.tiles.map((tile) => [tile.pane, tile]));
}

/** The grid each tile of `landed` holds where it lands, by its pane. */
const gridsLanded = (landed: ReadonlyMap<string, Landed>): Map<string, Grid> => new Map([...landed].map(([pane, { grid }]) => [pane, grid]));

/**
 * A tile moved by its header, end to end on the app itself: the gesture's
 * owner (`runtime.stageGesture`) as the page holds it — its press's
 * picture asked of the real zones door, its release aimed at a zone by the
 * page's own hit-test at a point of a tile as the stage's CSS draws it, and
 * asked of the real ask door as an item of the team's shape. What is
 * waited for is the program's own word: the move's picture pinned, the
 * door's outcome, the machine's snapshot as the page hears it, the deck's
 * once its journal is flushed — and, the scenario's agents telling their
 * terminal's size, their programs' own word on it.
 */
describe("a tile moved by its header, on the host", () => {
  const host = useHost();
  let deck: Deck | null = null;

  afterEach(() => {
    deck?.dispose();
    deck = null;
  });

  /** A team of five up and bound — its lead, then impl-1, impl-2, reviewer
   * and analyst, in the deck's order — open on the stage of a window 1440 ×
   * 900, laid lead + others from the crumb's ⋯, nothing of it owed: the
   * shape the machine's snapshot says (`shape`), the frame the stage shows
   * (`shown`), and what each program said of its tile's grid there
   * (`pressed`). */
  async function fiveAsLeadOthers(d: Deck) {
    const project = await d.projectUp();
    const lead = await d.addAgent({ role: "lead" });
    await d.upAndBound(lead);
    const team = d.pane(lead).team.teamId;
    expect(await d.runtime.stageActions.enterTeam(project.id, team)).toEqual(DONE);
    const impl1 = await d.memberUp(team, "impl-1");
    const impl2 = await d.memberUp(team, "impl-2");
    const reviewer = await d.memberUp(team, "reviewer");
    const analyst = await d.memberUp(team, "analyst");
    await host().until("the five are up, nothing of them owed", () => d.settled(), 15_000);
    const even = await shapeOf(d, team);
    expect(await d.runtime.stageActions.shape(project.id, team, { intent: { kind: "leadOthers" }, asker: "crumb" })).toEqual({
      kind: "done",
      outcome: { kind: "applied", step: { kind: "leadOthers", lead } },
    });
    const shape = await shapeMovedFrom(host(), d, team, even);
    expect(shape).toMatchObject({ team, custom: true, places: [lead, impl1, impl2, reviewer, analyst], undo: { kind: "leadOthers", lead } });
    // The lead 102 × 52 on the left, the four others 67 × 11 each, one
    // over another on the right.
    const shown = shownNow(d, project);
    const grids = await gridsOf(shown.ask, WIDE);
    const stack = { cols: 67, rows: 11 };
    expect(grids).toEqual(
      new Map([
        [lead, { cols: 102, rows: 52 }],
        [impl1, stack],
        [impl2, stack],
        [reviewer, stack],
        [analyst, stack],
      ]),
    );
    const pressed = await saidAt(host(), d, grids);
    return { project, team, lead, impl1, impl2, reviewer, analyst, shape, shown, pressed };
  }

  /** What `pane`'s program said of its terminal in `said`. */
  function saidOf(said: ReadonlyMap<string, PtySaid>, pane: string): PtySaid {
    const size = said.get(pane);
    if (size === undefined) throw new Error(`${pane}'s program said nothing`);
    return size;
  }

  it("moves a tile beside another as one step of the team's shape — the zones over the tiles as the stage draws them, the terminals held until the step is written, the machine's tree the one the zone laid, the keyboard on the tile moved, no plaque — each tile laid anew hearing one resize, to the grid its zone said, and the lead none; Undo from the team's ⋯ takes it back in one step", async () => {
    const d = (deck = await startDeck(host(), { sizes: true }, { stage: WIDE, lay: "tiles" }));
    const { project, team, lead, impl1, impl2, reviewer, analyst, shape, shown, pressed } = await fiveAsLeadOthers(d);
    const gesture = d.runtime.stageGesture;
    const view = () => d.runtime.deckStore.getSnapshot().viewByProject[project.id];
    // Lead + others' plaque is up, and the keyboard is not on analyst.
    expect(d.runtime.hints.current()).toEqual({ kind: "shaped", projectId: project.id, team, step: { kind: "leadOthers", lead } });
    expect(view()?.select).not.toBe(analyst);

    // What the stage shows as the move's picture goes.
    let pictured = false;
    let shownAsItWent: StageFrame | null = null;
    const stop = gesture.subscribe(() => {
      if (gesture.getSnapshot() !== null) pictured = true;
      else if (pictured && shownAsItWent === null) shownAsItWent = shownNow(d, project);
    });
    let moved: TeamShape | null = null;
    const mark = host().tape.length;
    const zonesAsk: ZonesAsk = { frame: shown.ask, area: WIDE, source: analyst };
    const was = drawn(shown.frame);
    const stack = [impl1, impl2, reviewer, analyst];
    let landed = new Map<string, Landed>();
    try {
      // Pressed by analyst's header: every terminal's size held at once, its
      // zones asked of the zones door, the move's picture pinned — the stage
      // as it stood.
      const ask: MoveGestureAsk = { projectId: project.id, team, ask: shown.ask, source: analyst };
      gesture.startMove(ask);
      expect(gesture.held()).toBe(true);
      const picture = movePicture(await pictureOf(host(), d));
      expect(callsOf(host(), "arrangement_zones", mark)).toEqual([{ ask: zonesAsk }]);
      const { zones } = picture;
      expect(drawn(picture.frame)).toEqual(was);

      // Each other tile's zones cover it as the stage's CSS draws it; the
      // tile moved has none — dimmed where it stands.
      expect(zones.source).toBe(analyst);
      expectAt(zones.sourceTile, was.get(analyst), "the source's tile");
      expect(zones.targets.map(({ pane }) => pane)).toEqual([lead, impl1, impl2, reviewer]);
      for (const target of zones.targets) expectCovered(zones, target.pane, was.get(target.pane));

      // Aimed 8 px in from the right edge of impl-2's tile as drawn, half way
      // down: its right strip. The stack closes up to three rows, impl-2
      // halved with analyst beside it — impl-1 67 × 15, impl-2 33 × 15,
      // analyst 33 × 15, reviewer 67 × 15 — the lead as it was.
      const box = was.get(impl2);
      if (box === undefined) throw new Error("no tile of impl-2 drawn");
      const aim = aimAt(zones, { x: box.right - 8, y: middleOf(box).y });
      expect(aim).toMatchObject({ target: impl2, how: "right" });
      landed = landedBy(aim);
      expect(gridsLanded(landed)).toEqual(
        new Map([
          [impl1, { cols: 67, rows: 15 }],
          [impl2, { cols: 33, rows: 15 }],
          [analyst, { cols: 33, rows: 15 }],
          [reviewer, { cols: 67, rows: 15 }],
        ]),
      );

      // Released there, the ask door's answer held on its way to the page:
      // the machine applied the move — its snapshot says the tree the zone
      // laid — while the stage still shows the press's picture and holds
      // every terminal's size: every layout since the press held, and no
      // program heard a size.
      const answering = host().hold({ reply: "arrangement_ask" });
      const releasing = gesture.releaseMove(aim);
      try {
        await answering.caught;
        moved = await shapeMovedFrom(host(), d, team, shape);
        expect(moved).toMatchObject({ team, custom: true, places: [lead, impl1, impl2, analyst, reviewer], undo: { kind: "moved", pane: analyst } });
        expect([gesture.getSnapshot(), gesture.held()]).toEqual([picture, true]);
        const layouts = laid(host(), mark).map(({ layout }) => layout.held);
        expect(layouts.length).toBeGreaterThan(0);
        expect(layouts).toEqual(layouts.map(() => true));
        for (const pane of [lead, ...stack]) expect(d.ptySize(pane), pane).toEqual(saidOf(pressed, pane));
      } finally {
        answering.release();
      }
      await releasing;
      expect([gesture.getSnapshot(), gesture.held()]).toEqual([null, false]);
    } finally {
      stop();
    }

    // One item asked of the machine, the move, and one step taken: the
    // tile moved beside its target. No plaque: the move stands under the
    // hand that made it, and lead + others' came down.
    expect(callsOf(host(), "arrangement_ask", mark)).toEqual([{ team, intent: { kind: "move", zones: zonesAsk, target: impl2, how: "right" } }]);
    expect(answersTo(host(), "arrangement_ask", mark)).toEqual([{ rev: expect.any(Number), outcome: { kind: "applied", step: { kind: "moved", pane: analyst } } }]);
    expect(d.runtime.hints.current()).toBeNull();
    // The deck written: the keyboard on the tile moved.
    await flushed(host(), d);
    expect(view()?.select).toBe(analyst);

    // What the stage showed as the picture went — and shows still: each
    // tile the zone laid anew drawn where it said, the lead where it was.
    if (shownAsItWent === null) throw new Error("the move's picture never went");
    const went: StageFrame = shownAsItWent;
    expect(shownNow(d, project)).toEqual(went);
    const now = drawn(went.frame);
    for (const [pane, tile] of landed) expectAt(now.get(pane), tile.rect, pane);
    expectAt(now.get(lead), was.get(lead), lead);
    // The frame door counts the grid the zone said in each.
    const grids = await gridsOf(went.ask, WIDE);
    expect(grids).toEqual(new Map([...gridsLanded(landed), [lead, saidOf(pressed, lead).grid]]));

    // Each tile laid anew hears one resize, to the grid its zone said; the
    // lead hears none.
    const released = await saidAt(host(), d, gridsLanded(landed));
    expect(resizesFrom(pressed, released, stack)).toEqual([1, 1, 1, 1]);
    expect(d.ptySize(lead)).toEqual(saidOf(pressed, lead));

    // Undo from the team's ⋯: one item asked, the move taken back in one
    // step — lead + others as it stood, no plaque — each of the four one
    // resize back to its grid there, the lead none.
    const undoMark = host().tape.length;
    expect(await d.runtime.stageActions.shape(project.id, team, { intent: { kind: "undo" }, asker: "crumb" })).toEqual({
      kind: "done",
      outcome: { kind: "undone", unhide: [] },
    });
    expect(callsOf(host(), "arrangement_ask", undoMark)).toEqual([{ team, intent: { kind: "undo" } }]);
    expect(await shapeMovedFrom(host(), d, team, moved)).toMatchObject({ team, custom: true, places: shape?.places, undo: null });
    expect(shownNow(d, project).frame).toEqual(shown.frame);
    expect(d.runtime.hints.current()).toBeNull();
    const back = await saidAt(host(), d, new Map(stack.map((pane) => [pane, saidOf(pressed, pane).grid])));
    expect(resizesFrom(released, back, stack)).toEqual([1, 1, 1, 1]);
    expect(d.ptySize(lead)).toEqual(saidOf(pressed, lead));
  });

  it("trades a tile's place with the one whose centre it is released on, as one step of the team's shape — the two drawn where the zone said, the keyboard on the tile moved — each of the two hearing one resize, to the grid its zone said, and no other tile any", async () => {
    const d = (deck = await startDeck(host(), { sizes: true }, { stage: WIDE, lay: "tiles" }));
    const { project, team, lead, impl1, impl2, reviewer, analyst, shape, shown, pressed } = await fiveAsLeadOthers(d);
    const gesture = d.runtime.stageGesture;
    const view = () => d.runtime.deckStore.getSnapshot().viewByProject[project.id];
    // Lead + others' plaque is up, and the keyboard is not on impl-2.
    expect(d.runtime.hints.current()).toEqual({ kind: "shaped", projectId: project.id, team, step: { kind: "leadOthers", lead } });
    expect(view()?.select).not.toBe(impl2);
    const was = drawn(shown.frame);

    // Pressed by impl-2's header, aimed at the middle of the lead's tile as
    // drawn: its centre, a swap. The two trade places, each its shares —
    // impl-2 102 × 52 where the lead stood, the lead 67 × 11 where impl-2
    // stood — and no other tile changes.
    const mark = host().tape.length;
    gesture.startMove({ projectId: project.id, team, ask: shown.ask, source: impl2 });
    const { zones } = movePicture(await pictureOf(host(), d));
    const aim = aimAt(zones, middleOf(was.get(lead)));
    expect(aim).toMatchObject({ target: lead, how: "swap" });
    const landed = landedBy(aim);
    expect(gridsLanded(landed)).toEqual(
      new Map([
        [lead, { cols: 67, rows: 11 }],
        [impl2, { cols: 102, rows: 52 }],
      ]),
    );
    expectAt(landed.get(impl2)?.rect, was.get(lead), "impl-2 landed");
    expectAt(landed.get(lead)?.rect, was.get(impl2), "the lead landed");

    // Released there: one item asked, one step taken — the two traded.
    await gesture.releaseMove(aim);
    expect([gesture.getSnapshot(), gesture.held()]).toEqual([null, false]);
    expect(callsOf(host(), "arrangement_ask", mark)).toEqual([
      { team, intent: { kind: "move", zones: { frame: shown.ask, area: WIDE, source: impl2 }, target: lead, how: "swap" } },
    ]);
    expect(answersTo(host(), "arrangement_ask", mark)).toEqual([{ rev: expect.any(Number), outcome: { kind: "applied", step: { kind: "swapped", pane: impl2 } } }]);
    expect(await shapeMovedFrom(host(), d, team, shape)).toMatchObject({
      team,
      custom: true,
      places: [impl2, impl1, lead, reviewer, analyst],
      undo: { kind: "swapped", pane: impl2 },
    });
    // No plaque: lead + others' came down.
    expect(d.runtime.hints.current()).toBeNull();
    await flushed(host(), d);
    expect(view()?.select).toBe(impl2);

    // The two drawn where each other stood, the rest where they were.
    const now = drawn(shownNow(d, project).frame);
    expectAt(now.get(impl2), was.get(lead), "impl-2");
    expectAt(now.get(lead), was.get(impl2), "the lead");
    for (const pane of [impl1, reviewer, analyst]) expectAt(now.get(pane), was.get(pane), pane);

    // Each of the two hears one resize, to the grid its zone said; no other
    // tile hears any.
    const released = await saidAt(host(), d, gridsLanded(landed));
    expect(resizesFrom(pressed, released, [impl2, lead])).toEqual([1, 1]);
    for (const pane of [impl1, reviewer, analyst]) expect(d.ptySize(pane), pane).toEqual(saidOf(pressed, pane));
  });
});
