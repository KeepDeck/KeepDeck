import { afterEach, describe, expect, it, vi } from "vitest";
import { teamedWorkspace } from "../domain/deck/reducer.testSupport";
import type { CornerAsk } from "../ipc/generated/arrangement/CornerAsk";
import type { FrameAsk } from "../ipc/generated/arrangement/FrameAsk";
import type { Intent } from "../ipc/generated/arrangement/Intent";
import type { PressAsk } from "../ipc/generated/arrangement/PressAsk";
import type { TrackAsk } from "../ipc/generated/arrangement/TrackAsk";
import type { StageArea } from "../ipc/generated/terminal/StageArea";
import { log } from "../ipc/log";
import type { ShapeAsk, ShapeResult } from "../presentation/stage/afterShape";
import type { StageFrame } from "../presentation/stage/frameKey";
import { cornerRidden, riddenFrame } from "../presentation/stage/stageCss";
import type { Travel } from "../presentation/stage/trackPoint";
import { frameDoor, shownFrame as doorFrame } from "./stageFrames.test-support";
import type { MoveAim } from "../presentation/stage/dropZones";
import { createStageGesture, pinnedOn, shownFrame, type PinnedGesture } from "./stageGesture";
import { GESTURE_TEAM as ASK, CORNER_PRESS, cornerAt, MOVE_PRESS, PRESS, trackAt, trackDoor, ZONES, zonesDoor } from "./stageGesture.test-support";
import { createStageMeasure } from "./stageMeasure";

/** The stage's area as the surface last measured it. */
const AREA: StageArea = { width: 1440, height: 860 };

/** The divider the press names, at the stage's area, as an intent names it. */
const TRACK_ASK: TrackAsk = { frame: ASK, area: AREA, between: PRESS.between, alone: false };

/** What the press asks of the track door: the divider's track. */
const PRESS_ASK: PressAsk = { kind: "divider", ...TRACK_ASK };

/** ASK as a minimize of pane-1 would leave it, and of the stack of pane-2
 * and pane-3 (trackAt). */
const BEFORE_GONE: FrameAsk = { ...ASK, view: { hidden: ["pane-1"], maximized: null } };
const AFTER_GONE: FrameAsk = { ...ASK, view: { hidden: ["pane-2", "pane-3"], maximized: null } };

/** The corner CORNER_PRESS names, at the stage's area, as an intent names
 * it: by the first divider of each axis that meets there. */
const CORNER_ASK: CornerAsk = { frame: ASK, area: AREA, across: PRESS.between, down: { before: "pane-2", after: "pane-3" }, alone: false };

/** What the corner's press asks of the track door: its two tracks. */
const CORNER_PRESS_ASK: PressAsk = { kind: "corner", ...CORNER_ASK };

/** ASK as a minimize of the side of each entry of the corner's `past`
 * (cornerAt) would leave it, in that order. */
const CORNER_GONE: FrameAsk[] = [
  ["pane-1"],
  ["pane-2", "pane-3"],
  ["pane-2"],
  ["pane-3"],
  ["pane-1", "pane-2"],
  ["pane-1", "pane-3"],
  ["pane-2", "pane-3"],
  ["pane-2", "pane-3"],
].map((hidden) => ({ ...ASK, view: { hidden, maximized: null } }));

/** Past every promise and timer queued so far. */
const flush = () => new Promise<void>((resolve) => setTimeout(resolve, 0));

const disposals: (() => void)[] = [];
afterEach(() => {
  for (const dispose of disposals.splice(0)) dispose();
  vi.restoreAllMocks();
  vi.useRealTimers();
});

/** Where the gesture asks a team's shape: each item asked, in order, and
 * ended only when the case ends it — as the stage's writer ends one once
 * its view is written. */
function stageOf() {
  const asked: [string, string, ShapeAsk][] = [];
  const ends: (() => void)[] = [];
  return {
    stage: {
      shape(workspaceId: string, team: string, ask: ShapeAsk): Promise<ShapeResult> {
        asked.push([workspaceId, team, ask]);
        return new Promise((resolve) => ends.push(() => resolve({ kind: "unanswered" })));
      },
    },
    asked,
    end() {
      for (const end of ends.splice(0)) end();
    },
  };
}

/** The gesture over test doors, the stage measured at AREA unless the case
 * says it was not; each change it told, as whether it holds and the
 * picture pinned. */
function rig({ measured = true } = {}) {
  const tracks = trackDoor();
  const frames = frameDoor();
  const zones = zonesDoor();
  const areas: (StageArea | undefined)[] = [];
  const shapes = stageOf();
  const measure = createStageMeasure();
  if (measured) measure.set({ area: AREA, n: 1 });
  const gesture = createStageGesture({
    track: tracks.door,
    frame: (asks, area) => {
      areas.push(area);
      return frames.door(asks, area);
    },
    zones: zones.door,
    stage: shapes.stage,
    measure,
  });
  const heard: [boolean, PinnedGesture | null][] = [];
  gesture.subscribe(() => heard.push([gesture.held(), gesture.getSnapshot()]));
  disposals.push(gesture.dispose);
  return { gesture, tracks, frames, zones, areas, shapes, heard };
}

/** A rig whose gesture began on PRESS and has its picture pinned. */
async function pinned() {
  const deck = rig();
  deck.gesture.start(PRESS);
  await flush();
  if (deck.gesture.getSnapshot() === null) throw new Error("nothing pinned");
  deck.heard.splice(0);
  return deck;
}

describe("a divider's gesture over the stage", () => {
  it("holds the terminals from its start, asks the track and then the press's frames at the stage's area, and pins the picture once both are in", async () => {
    const deck = rig();
    deck.frames.hold();

    deck.gesture.start(PRESS);
    expect(deck.gesture.held()).toBe(true);
    expect(deck.gesture.getSnapshot()).toBeNull();
    expect(deck.tracks.asked).toEqual([PRESS_ASK]);
    await flush();
    expect(deck.frames.calls).toEqual([[ASK, BEFORE_GONE, AFTER_GONE]]);
    expect(deck.areas).toEqual([AREA]);
    expect(deck.gesture.getSnapshot()).toBeNull();

    deck.frames.release();
    await flush();
    const track = trackAt(1);
    expect(deck.gesture.getSnapshot()).toEqual({
      kind: "divider",
      workspaceId: "ws-1",
      ask: ASK,
      ...riddenFrame(doorFrame(ASK), track),
      track,
      after: { before: doorFrame(BEFORE_GONE), after: doorFrame(AFTER_GONE) },
    });
    expect(deck.gesture.held()).toBe(true);
    expect(deck.heard.map(([held, picture]) => [held, picture !== null])).toEqual([
      [true, false],
      [true, true],
    ]);
  });

  it("takes the track and the frames only of one state of the machine: of two, both are asked again", async () => {
    const deck = rig();
    deck.frames.hold();
    // The machine's state moved on between the track and the frames.
    deck.frames.rev = 2;
    deck.gesture.start(PRESS);
    await flush();
    deck.tracks.rev = 2;

    deck.frames.give();
    await flush();
    expect(deck.gesture.getSnapshot()).toBeNull();
    expect(deck.tracks.asked).toEqual([PRESS_ASK, PRESS_ASK]);
    expect(deck.frames.calls).toHaveLength(2);

    deck.frames.give();
    await flush();
    expect(deck.gesture.getSnapshot()).toMatchObject({ kind: "divider", track: { rev: 2 } });
  });

  it("drops a track asked for a gesture that is over: no frames asked for it", async () => {
    const deck = rig();
    deck.tracks.hold();
    deck.gesture.start(PRESS);
    deck.gesture.cancel();

    deck.tracks.release();
    await flush();

    expect(deck.frames.calls).toEqual([]);
    expect(deck.gesture.held()).toBe(false);
  });

  it("drops frames asked for a gesture that is over: nothing pinned, nothing held", async () => {
    const deck = rig();
    deck.frames.hold();
    deck.gesture.start(PRESS);
    await flush();
    deck.gesture.cancel();

    deck.frames.release();
    await flush();

    expect(deck.gesture.getSnapshot()).toBeNull();
    expect(deck.gesture.held()).toBe(false);
    expect(deck.heard).toEqual([
      [true, null],
      [false, null],
    ]);
  });

  it("pins only the gesture that lasts: an answer for the one it replaced is dropped", async () => {
    const deck = rig();
    deck.frames.hold();
    deck.gesture.start(PRESS);
    await flush();
    deck.gesture.start({ ...PRESS, workspaceId: "ws-2" });
    await flush();

    deck.frames.release();
    await flush();

    expect(deck.heard.flatMap(([, picture]) => (picture === null ? [] : [picture.workspaceId]))).toEqual(["ws-2"]);
  });

  it.each(["answered", "lost"])("lets go of both the picture and the terminals when the resize reply is %s", async (reply) => {
    const deck = await pinned();
    const picture = deck.gesture.getSnapshot();
    vi.useFakeTimers();

    const released = deck.gesture.release(40);
    expect(deck.shapes.asked).toEqual([["ws-1", "team-1", { intent: { kind: "resize", track: TRACK_ASK, by: 40 }, asker: "divider" }]]);
    await vi.advanceTimersByTimeAsync(0);
    expect(deck.gesture.held()).toBe(true);
    expect(deck.gesture.getSnapshot()).toBe(picture);
    expect(deck.heard).toEqual([]);

    if (reply === "lost") {
      await vi.advanceTimersByTimeAsync(5_100);
    } else {
      deck.shapes.end();
    }
    await released;
    expect(deck.gesture.held()).toBe(false);
    expect(deck.gesture.getSnapshot()).toBeNull();
    expect(deck.heard).toEqual([[false, null]]);
  });

  it.each<[string, number, Intent]>([
    ["past the stack's least size: the stack minimized", 130, { kind: "gestureMinimized", panes: ["pane-2", "pane-3"] }],
    ["past pane-1's least size: pane-1 minimized", -80, { kind: "gestureMinimized", panes: ["pane-1"] }],
    ["toward the stack", 40, { kind: "resize", track: TRACK_ASK, by: 40 }],
    ["toward pane-1", -30, { kind: "resize", track: TRACK_ASK, by: -30 }],
    ["at the stack's least size, not past it", 110, { kind: "resize", track: TRACK_ASK, by: 100 }],
    ["at pane-1's least size, not past it", -60, { kind: "resize", track: TRACK_ASK, by: -50 }],
  ])("asks a release %s as an item of the team's shape from a divider", async (_, travel, intent) => {
    const deck = await pinned();

    void deck.gesture.release(travel);

    expect(deck.shapes.asked).toEqual([["ws-1", "team-1", { intent, asker: "divider" }]]);
  });

  it("asks nothing of a release before the picture is pinned, and lets the hold go", async () => {
    const deck = rig();
    deck.frames.hold();
    deck.gesture.start(PRESS);
    await flush();

    await deck.gesture.release(130);
    expect(deck.gesture.held()).toBe(false);
    deck.frames.release();
    await flush();

    expect(deck.shapes.asked).toEqual([]);
    expect(deck.gesture.getSnapshot()).toBeNull();
  });

  it("lets the picture and the hold go when called off, asking nothing", async () => {
    const deck = await pinned();

    deck.gesture.cancel();

    expect(deck.gesture.held()).toBe(false);
    expect(deck.gesture.getSnapshot()).toBeNull();
    expect(deck.heard).toEqual([[false, null]]);
    expect(deck.shapes.asked).toEqual([]);
  });

  it.each<[string, (deck: ReturnType<typeof rig>) => void, string]>([
    ["the track door's refusal", (deck) => deck.tracks.fail({ kind: "refused", why: { kind: "noDivider" } }), '{"kind":"refused","why":{"kind":"noDivider"}}'],
    ["no answer from the track door", (deck) => deck.tracks.fail({ kind: "unreachable" }), '{"kind":"unreachable"}'],
    ["the frame door's refusal", (deck) => deck.frames.fail({ kind: "refused", why: { kind: "noChrome" } }), '{"kind":"refused","why":{"kind":"noChrome"}}'],
  ])("logs %s with its code: no gesture, the hold let go", async (_, fail, code) => {
    const warn = vi.spyOn(log, "warn");
    const deck = rig();
    fail(deck);

    deck.gesture.start(PRESS);
    await flush();

    expect(warn).toHaveBeenCalledWith("web:stage", expect.stringContaining(code));
    expect(deck.gesture.held()).toBe(false);
    expect(deck.gesture.getSnapshot()).toBeNull();
  });

  it("pins the picture of the kind the track door answers: a corner's for a corner's tracks, whatever was pressed", async () => {
    const measure = createStageMeasure();
    measure.set({ area: AREA, n: 1 });
    const frames = frameDoor();
    const gesture = createStageGesture({
      track: () => Promise.resolve({ kind: "answered", track: cornerAt(1) }),
      frame: frames.door,
      zones: zonesDoor().door,
      stage: stageOf().stage,
      measure,
    });
    disposals.push(gesture.dispose);

    gesture.start(PRESS);
    await flush();

    expect(frames.calls).toEqual([[ASK, ...CORNER_GONE]]);
    expect(gesture.getSnapshot()).toMatchObject({ kind: "corner", corner: cornerAt(1), after: CORNER_GONE.map(doorFrame) });
  });

  it("starts nothing before the stage is measured, and logs it", () => {
    const warn = vi.spyOn(log, "warn");
    const deck = rig({ measured: false });

    deck.gesture.start(PRESS);

    expect(deck.gesture.held()).toBe(false);
    expect(deck.tracks.asked).toEqual([]);
    expect(warn).toHaveBeenCalledWith("web:stage", expect.stringContaining("no stage measured"));
  });

  it("asks a double-click's split equal as an item of the team's shape from a divider, holding nothing", async () => {
    const deck = rig();

    void deck.gesture.equalize({ ...PRESS, alone: true });

    expect(deck.shapes.asked).toEqual([["ws-1", "team-1", { intent: { kind: "equalize", track: { ...TRACK_ASK, alone: true } }, asker: "divider" }]]);
    expect(deck.gesture.held()).toBe(false);
    expect(deck.heard).toEqual([]);
  });
});

/** A rig whose gesture began on CORNER_PRESS and has its picture pinned. */
async function cornerPinned() {
  const deck = rig();
  deck.gesture.startCorner(CORNER_PRESS);
  await flush();
  if (deck.gesture.getSnapshot() === null) throw new Error("nothing pinned");
  deck.heard.splice(0);
  return deck;
}

describe("a corner's gesture over the stage", () => {
  it("holds the terminals from its start, asks the corner's two tracks and then the press's frames — the team's, and one for each side a release may minimize — and pins a corner's picture once both are in", async () => {
    const deck = rig();
    deck.frames.hold();

    deck.gesture.startCorner(CORNER_PRESS);
    expect(deck.gesture.held()).toBe(true);
    expect(deck.gesture.getSnapshot()).toBeNull();
    expect(deck.tracks.asked).toEqual([CORNER_PRESS_ASK]);
    await flush();
    expect(deck.frames.calls).toEqual([[ASK, ...CORNER_GONE]]);
    expect(deck.frames.calls[0]).toHaveLength(9);
    expect(deck.areas).toEqual([AREA]);
    expect(deck.gesture.getSnapshot()).toBeNull();

    deck.frames.release();
    await flush();
    const corner = cornerAt(1);
    expect(deck.gesture.getSnapshot()).toEqual({
      kind: "corner",
      workspaceId: "ws-1",
      ask: ASK,
      ...cornerRidden(doorFrame(ASK), corner),
      corner,
      after: CORNER_GONE.map(doorFrame),
    });
    expect(deck.gesture.held()).toBe(true);
    expect(deck.heard.map(([held, picture]) => [held, picture !== null])).toEqual([
      [true, false],
      [true, true],
    ]);
  });

  it("names the corner by the first divider of each axis that meets there, its boundaries alone with ⌥", () => {
    const deck = rig();
    const cross = { across: [PRESS.between, { before: "pane-3", after: "pane-4" }], down: [{ before: "pane-2", after: "pane-3" }] };

    deck.gesture.startCorner({ ...CORNER_PRESS, corner: cross, alone: true });

    expect(deck.tracks.asked).toEqual([{ ...CORNER_PRESS_ASK, alone: true }]);
  });

  it("takes the tracks and the frames only of one state of the machine: of two, both are asked again", async () => {
    const deck = rig();
    deck.frames.hold();
    deck.frames.rev = 2;
    deck.gesture.startCorner(CORNER_PRESS);
    await flush();
    deck.tracks.rev = 2;

    deck.frames.give();
    await flush();
    expect(deck.gesture.getSnapshot()).toBeNull();
    expect(deck.tracks.asked).toEqual([CORNER_PRESS_ASK, CORNER_PRESS_ASK]);
    expect(deck.frames.calls).toHaveLength(2);

    deck.frames.give();
    await flush();
    expect(deck.gesture.getSnapshot()).toMatchObject({ kind: "corner", corner: { rev: 2 } });
  });

  it("drops tracks asked for a gesture that is over: no frames asked for them", async () => {
    const deck = rig();
    deck.tracks.hold();
    deck.gesture.startCorner(CORNER_PRESS);
    deck.gesture.cancel();

    deck.tracks.release();
    await flush();

    expect(deck.frames.calls).toEqual([]);
    expect(deck.gesture.held()).toBe(false);
    expect(deck.gesture.getSnapshot()).toBeNull();
  });

  it("keeps the picture and the hold until the release's item of the shape has ended, then lets both go in one change", async () => {
    const deck = await cornerPinned();
    const picture = deck.gesture.getSnapshot();

    const released = deck.gesture.releaseCorner({ x: 40, y: 20 });
    expect(deck.shapes.asked).toEqual([["ws-1", "team-1", { intent: { kind: "resizeCorner", corner: CORNER_ASK, by: { across: 40, down: 20 } }, asker: "divider" }]]);
    await flush();
    expect(deck.gesture.held()).toBe(true);
    expect(deck.gesture.getSnapshot()).toBe(picture);
    expect(deck.heard).toEqual([]);

    deck.shapes.end();
    await released;
    expect(deck.gesture.held()).toBe(false);
    expect(deck.gesture.getSnapshot()).toBeNull();
    expect(deck.heard).toEqual([[false, null]]);
  });

  it.each<[string, Travel, Intent]>([
    ["with neither boundary past its least size: both resized, each by its own travel", { x: 40, y: -20 }, { kind: "resizeCorner", corner: CORNER_ASK, by: { across: 40, down: -20 } }],
    ["at both least sizes, not past them", { x: 110, y: -50 }, { kind: "resizeCorner", corner: CORNER_ASK, by: { across: 100, down: -40 } }],
    ["past the stack's least size across: the stack minimized", { x: 130, y: 10 }, { kind: "gestureMinimized", panes: ["pane-2", "pane-3"] }],
    ["past pane-2's least size down: pane-2 minimized", { x: 10, y: -70 }, { kind: "gestureMinimized", panes: ["pane-2"] }],
    ["past pane-1's and pane-3's least sizes: both minimized", { x: -80, y: 70 }, { kind: "gestureMinimized", panes: ["pane-1", "pane-3"] }],
  ])("asks a release %s, as an item of the team's shape from a divider", async (_, travel, intent) => {
    const deck = await cornerPinned();

    void deck.gesture.releaseCorner(travel);

    expect(deck.shapes.asked).toEqual([["ws-1", "team-1", { intent, asker: "divider" }]]);
  });

  it("asks nothing of a release before the picture is pinned, and lets the hold go", async () => {
    const deck = rig();
    deck.frames.hold();
    deck.gesture.startCorner(CORNER_PRESS);
    await flush();

    await deck.gesture.releaseCorner({ x: 130, y: 70 });
    expect(deck.gesture.held()).toBe(false);
    deck.frames.release();
    await flush();

    expect(deck.shapes.asked).toEqual([]);
    expect(deck.gesture.getSnapshot()).toBeNull();
  });

  it("calls a gesture off released as the other kind's: a corner's by a divider's release, a divider's by a corner's", async () => {
    const corner = await cornerPinned();
    await corner.gesture.release(40);
    const divider = await pinned();
    await divider.gesture.releaseCorner({ x: 40, y: 20 });

    for (const deck of [corner, divider]) {
      expect(deck.shapes.asked).toEqual([]);
      expect(deck.gesture.held()).toBe(false);
      expect(deck.heard).toEqual([[false, null]]);
    }
  });

  it("lets the picture and the hold go when called off, asking nothing", async () => {
    const deck = await cornerPinned();

    deck.gesture.cancel();

    expect(deck.gesture.held()).toBe(false);
    expect(deck.gesture.getSnapshot()).toBeNull();
    expect(deck.heard).toEqual([[false, null]]);
    expect(deck.shapes.asked).toEqual([]);
  });

  it.each<[string, (deck: ReturnType<typeof rig>) => void, string]>([
    ["the track door's refusal", (deck) => deck.tracks.fail({ kind: "refused", why: { kind: "noCorner" } }), '{"kind":"refused","why":{"kind":"noCorner"}}'],
    ["no answer from the track door", (deck) => deck.tracks.fail({ kind: "unreachable" }), '{"kind":"unreachable"}'],
    ["the frame door's refusal", (deck) => deck.frames.fail({ kind: "refused", why: { kind: "noChrome" } }), '{"kind":"refused","why":{"kind":"noChrome"}}'],
  ])("logs %s with its code: no gesture, the hold let go", async (_, fail, code) => {
    const warn = vi.spyOn(log, "warn");
    const deck = rig();
    fail(deck);

    deck.gesture.startCorner(CORNER_PRESS);
    await flush();

    expect(warn).toHaveBeenCalledWith("web:stage", expect.stringContaining(code));
    expect(deck.gesture.held()).toBe(false);
    expect(deck.gesture.getSnapshot()).toBeNull();
  });

  it("starts nothing before the stage is measured, and logs it", () => {
    const warn = vi.spyOn(log, "warn");
    const deck = rig({ measured: false });

    deck.gesture.startCorner(CORNER_PRESS);

    expect(deck.gesture.held()).toBe(false);
    expect(deck.tracks.asked).toEqual([]);
    expect(warn).toHaveBeenCalledWith("web:stage", expect.stringContaining("no stage measured"));
  });

  it("asks a double-click the splits of both its boundaries equal, as an item of the team's shape from a divider, holding nothing", async () => {
    const deck = rig();

    void deck.gesture.equalizeCorner({ ...CORNER_PRESS, alone: true });

    expect(deck.shapes.asked).toEqual([["ws-1", "team-1", { intent: { kind: "equalizeCorner", corner: { ...CORNER_ASK, alone: true } }, asker: "divider" }]]);
    expect(deck.gesture.held()).toBe(false);
    expect(deck.heard).toEqual([]);
  });
});

/** What MOVE_PRESS asks of the zones door, at the stage's area. */
const ZONES_ASK = { frame: ASK, area: AREA, source: "pane-3" };

/** Where a move is aimed, on ZONES: at a zone of `target`, `how` it moves
 * pane-3, landing as ZONES lays that zone. */
function aimAt(target: string, how: MoveAim["how"]): MoveAim {
  const zone = ZONES.targets.find((tile) => tile.pane === target)?.zones.find((one) => one.how === how);
  if (zone === undefined) throw new Error(`no ${how} zone on ${target}`);
  return { target, how, lands: zone.lands };
}

/** A rig whose move began on MOVE_PRESS and has its zones pinned. */
async function movePinned() {
  const deck = rig();
  deck.gesture.startMove(MOVE_PRESS);
  await flush();
  if (deck.gesture.getSnapshot() === null) throw new Error("nothing pinned");
  deck.heard.splice(0);
  return deck;
}

describe("a tile's move by its header over the stage", () => {
  it("holds the terminals from its start, asks its zones once at the stage's area, and pins their picture of the press — the stage as it stood, nothing riding", async () => {
    const deck = rig();
    deck.zones.hold();

    deck.gesture.startMove(MOVE_PRESS);
    expect(deck.gesture.held()).toBe(true);
    expect(deck.gesture.getSnapshot()).toBeNull();
    expect(deck.zones.asked).toEqual([ZONES_ASK]);
    expect(deck.tracks.asked).toEqual([]);

    deck.zones.release();
    await flush();
    expect(deck.gesture.getSnapshot()).toEqual({ kind: "move", workspaceId: "ws-1", ask: ASK, frame: ZONES.frame, rides: [], lines: [], zones: ZONES });
    expect(deck.gesture.held()).toBe(true);
    expect(deck.zones.asked).toHaveLength(1);
    expect(deck.frames.calls).toEqual([]);
    expect(deck.heard.map(([held, picture]) => [held, picture !== null])).toEqual([
      [true, false],
      [true, true],
    ]);
  });

  it("asks a release aimed at a zone that lays tiles anew to move the tile there, from a divider — the picture and the hold kept until it has ended, then let go in one change", async () => {
    const deck = await movePinned();
    const picture = deck.gesture.getSnapshot();

    const released = deck.gesture.releaseMove(aimAt("pane-1", "right"));
    expect(deck.shapes.asked).toEqual([["ws-1", "team-1", expect.objectContaining({ intent: { kind: "move", zones: ZONES_ASK, target: "pane-1", how: "right" }, asker: "divider" })]]);
    await flush();
    expect(deck.gesture.held()).toBe(true);
    expect(deck.gesture.getSnapshot()).toBe(picture);
    expect(deck.heard).toEqual([]);

    deck.shapes.end();
    await released;
    expect(deck.gesture.held()).toBe(false);
    expect(deck.gesture.getSnapshot()).toBeNull();
    expect(deck.heard).toEqual([[false, null]]);
  });

  it("asks a swap by the zone it was aimed at, as it was aimed", async () => {
    const deck = await movePinned();

    void deck.gesture.releaseMove(aimAt("pane-2", "swap"));

    expect(deck.shapes.asked).toEqual([["ws-1", "team-1", expect.objectContaining({ intent: { kind: "move", zones: ZONES_ASK, target: "pane-2", how: "swap" }, asker: "divider" })]]);
  });

  it.each<[string, MoveAim | null]>([
    ["at a zone with no room", aimAt("pane-1", "left")],
    ["at a zone that stays", aimAt("pane-1", "above")],
    ["at no zone", null],
  ])("calls off a release aimed %s: nothing asked, the picture and the hold let go in one change", async (_, aim) => {
    const deck = await movePinned();

    await deck.gesture.releaseMove(aim);

    expect(deck.shapes.asked).toEqual([]);
    expect(deck.gesture.held()).toBe(false);
    expect(deck.gesture.getSnapshot()).toBeNull();
    expect(deck.heard).toEqual([[false, null]]);
  });

  it("asks nothing of a release before its zones are in, and lets the hold go", async () => {
    const deck = rig();
    deck.zones.hold();
    deck.gesture.startMove(MOVE_PRESS);

    await deck.gesture.releaseMove(aimAt("pane-1", "right"));
    expect(deck.gesture.held()).toBe(false);
    deck.zones.release();
    await flush();

    expect(deck.shapes.asked).toEqual([]);
    expect(deck.gesture.getSnapshot()).toBeNull();
  });

  it("drops zones asked for a move that is over: nothing pinned, nothing held", async () => {
    const deck = rig();
    deck.zones.hold();
    deck.gesture.startMove(MOVE_PRESS);
    deck.gesture.cancel();

    deck.zones.release();
    await flush();

    expect(deck.gesture.getSnapshot()).toBeNull();
    expect(deck.gesture.held()).toBe(false);
    expect(deck.heard).toEqual([
      [true, null],
      [false, null],
    ]);
  });

  it("pins only the move that lasts: zones asked for the one it replaced are dropped", async () => {
    const deck = rig();
    deck.zones.hold();
    deck.gesture.startMove(MOVE_PRESS);
    deck.gesture.startMove({ ...MOVE_PRESS, workspaceId: "ws-2" });

    deck.zones.release();
    await flush();

    expect(deck.heard.flatMap(([, picture]) => (picture === null ? [] : [picture.workspaceId]))).toEqual(["ws-2"]);
  });

  it("lets the picture and the hold go when called off, asking nothing", async () => {
    const deck = await movePinned();

    deck.gesture.cancel();

    expect(deck.gesture.held()).toBe(false);
    expect(deck.gesture.getSnapshot()).toBeNull();
    expect(deck.heard).toEqual([[false, null]]);
    expect(deck.shapes.asked).toEqual([]);
  });

  it("calls off a move released as a divider's or a corner's, and a divider's released as a move", async () => {
    const asDivider = await movePinned();
    await asDivider.gesture.release(40);
    const asCorner = await movePinned();
    await asCorner.gesture.releaseCorner({ x: 40, y: 20 });
    const divider = await pinned();
    await divider.gesture.releaseMove(aimAt("pane-1", "right"));

    for (const deck of [asDivider, asCorner, divider]) {
      expect(deck.shapes.asked).toEqual([]);
      expect(deck.gesture.held()).toBe(false);
      expect(deck.heard).toEqual([[false, null]]);
    }
  });

  it.each<[string, (deck: ReturnType<typeof rig>) => void, string]>([
    ["the zones door's refusal", (deck) => deck.zones.fail({ kind: "refused", why: { kind: "noSource" } }), '{"kind":"refused","why":{"kind":"noSource"}}'],
    ["no answer from the zones door", (deck) => deck.zones.fail({ kind: "unreachable" }), '{"kind":"unreachable"}'],
  ])("logs %s with its code: no gesture, the hold let go", async (_, fail, code) => {
    const warn = vi.spyOn(log, "warn");
    const deck = rig();
    fail(deck);

    deck.gesture.startMove(MOVE_PRESS);
    await flush();

    expect(warn).toHaveBeenCalledWith("web:stage", expect.stringContaining(code));
    expect(deck.gesture.held()).toBe(false);
    expect(deck.gesture.getSnapshot()).toBeNull();
  });

  it("starts nothing before the stage is measured, and logs it", () => {
    const warn = vi.spyOn(log, "warn");
    const deck = rig({ measured: false });

    deck.gesture.startMove(MOVE_PRESS);

    expect(deck.gesture.held()).toBe(false);
    expect(deck.zones.asked).toEqual([]);
    expect(warn).toHaveBeenCalledWith("web:stage", expect.stringContaining("no stage measured"));
  });
});

describe("the frame a workspace's stage shows", () => {
  /** The frame the stage's frames hold for any workspace. */
  const HELD: StageFrame = { ask: ASK, frame: doorFrame(ASK) };
  const frames = { of: () => HELD };

  it("is the press's picture on the stage of the gesture's workspace while one is pinned, else the frame held", async () => {
    const deck = await pinned();
    const [one, two] = [teamedWorkspace("ws-1", ["pane-1"]), teamedWorkspace("ws-2", ["pane-1"])];

    expect(shownFrame(frames, deck.gesture, one, undefined)).toBe(deck.gesture.getSnapshot());
    expect(shownFrame(frames, deck.gesture, two, undefined)).toBe(HELD);

    deck.gesture.cancel();
    expect(shownFrame(frames, deck.gesture, one, undefined)).toBe(HELD);
  });

  it("is a move's picture of the press while one is pinned: the stage as it stood, the frame its zones are laid in", async () => {
    const deck = await movePinned();
    const one = teamedWorkspace("ws-1", ["pane-1"]);

    expect(shownFrame(frames, deck.gesture, one, undefined)).toBe(deck.gesture.getSnapshot());
  });

  it("holds the press's picture as pinned on the gesture's workspace's stage alone", async () => {
    const deck = await pinned();
    const picture = deck.gesture.getSnapshot();
    expect(pinnedOn(picture, "ws-1")).toBe(picture);
    expect(pinnedOn(picture, "ws-2")).toBeNull();
    expect(pinnedOn(null, "ws-1")).toBeNull();
  });
});
