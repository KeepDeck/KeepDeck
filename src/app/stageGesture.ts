/**
 * A gesture over the stage — a divider's, a corner's, or a tile's moved by
 * its header — as the page holds it: the one owner of what the stage shows
 * and what the terminals hold while it lasts.
 *
 * - The gesture starts: every terminal's size is held at once
 *   (`Layout.held`), and what the press rides is asked of the arrangement
 *   (`arrangementTrack`): a divider's track — its press of the kind
 *   `divider` — or a corner's two, one for each boundary that meets there —
 *   of the kind `corner`. Then the frames of the press at the stage's area,
 *   each tile with the cells its hole holds there: the team as the stage
 *   shows it, and as a minimize of each side a release may minimize would
 *   leave it (`afterSides`). The two are taken only when they are of one
 *   state of the machine (the same `rev`); else both are asked again, while
 *   the gesture lasts. An answer asked for a gesture that is over —
 *   cancelled, or another begun — is dropped. A refusal of either door, or
 *   no answer, is logged with its code: no gesture, the hold let go.
 * - Once both are in, the press's picture is pinned, of the kind the answer
 *   is (`pinnedOf`): the stage shows it (`shownFrame`), the gesture's lines
 *   — a divider's one, a corner's one for each boundary — and the lines
 *   inside the parts they move riding them (`riddenFrame`, `cornerRidden`),
 *   in place of the frame of the deck — a member who came since stands off
 *   it — until the gesture ends.
 * - Released: what the release asks is the tracks' to say — a divider's
 *   (`releaseIntent`): past a way's least size, the members of that way's
 *   side minimized as the machine's step; anywhere else, the divider
 *   resized by the boundary's travel; a corner's (`cornerReleaseIntent`):
 *   past either least size, the members of the corner's entry for it
 *   minimized; anywhere else, both boundaries resized, each by its own
 *   travel. Either is an item of the team's shape, asked from a divider
 *   (`stage.shape`). The picture and the hold go together once the view is
 *   written or the wait for it expires. Released before both were in, or
 *   as the other kind's release, it is cancelled.
 * - Cancelled: nothing is asked; the picture and the hold go.
 * - A double-click asks the split of a divider, or those of a corner's two
 *   boundaries, equal, as an item of the team's shape: nothing is pinned or
 *   held for it.
 * - A tile moved by its header is the third kind: held at once, it asks the
 *   arrangement its zones (`arrangementZones`) at the stage's area — one
 *   answer of one state, its own picture of the press in it, so nothing is
 *   asked again — and pins that picture while it lasts: the live tiles stand.
 *   Released on a zone whose release lays tiles anew, it asks the machine to
 *   `move` the tile there, as an item of the team's shape asked from a
 *   divider — the open stage, as a corner's is — the picture and the hold
 *   kept while waiting for its answer. On a zone that stays, one with no
 *   room, none at all, or before its zones are in, it is cancelled.
 */
import type { Workspace, WorkspaceView } from "../domain/deck";
import type { arrangementFrame, arrangementTrack, arrangementZones } from "../ipc/arrangement";
import type { Between } from "../ipc/generated/arrangement/Between";
import type { Corner } from "../ipc/generated/arrangement/Corner";
import type { CornerAsk } from "../ipc/generated/arrangement/CornerAsk";
import type { CornerTrack } from "../ipc/generated/arrangement/CornerTrack";
import type { Frame } from "../ipc/generated/arrangement/Frame";
import type { FrameAsk } from "../ipc/generated/arrangement/FrameAsk";
import type { Intent } from "../ipc/generated/arrangement/Intent";
import type { PressAsk } from "../ipc/generated/arrangement/PressAsk";
import type { Pressed } from "../ipc/generated/arrangement/Pressed";
import type { Track } from "../ipc/generated/arrangement/Track";
import type { TrackAsk } from "../ipc/generated/arrangement/TrackAsk";
import type { Zones } from "../ipc/generated/arrangement/Zones";
import type { ZonesAsk } from "../ipc/generated/arrangement/ZonesAsk";
import type { StageArea } from "../ipc/generated/terminal/StageArea";
import { log } from "../ipc/log";
import type { ShapeAsk, ShapeResult } from "../presentation/stage/afterShape";
import type { MoveAim } from "../presentation/stage/dropZones";
import type { StageFrame } from "../presentation/stage/frameKey";
import { afterSides, minimizedAsk } from "../presentation/stage/minimize";
import { cornerOwn, cornerRidden, riddenFrame, type GestureLine, type LineProperty } from "../presentation/stage/stageCss";
import { cornerReleaseIntent, releaseIntent, type Travel } from "../presentation/stage/trackPoint";
import type { StageActions } from "./stageActions";
import { logFrameFault, type StageFrames } from "./stageFrames";
import type { StageMeasures } from "./stageMeasure";
import { stageReply } from "./stageReply";

/** A divider of `team`, open on `workspaceId`'s stage, pressed: the team's
 * frame `ask` as the stage shows it, the members the divider stands
 * `between`, and whether it moves `alone` (⌥) or with the boundaries linked
 * to it. */
export interface GestureAsk {
  workspaceId: string;
  team: string;
  ask: FrameAsk;
  between: Between;
  alone: boolean;
}

/** A corner of `team`'s frame, open on `workspaceId`'s stage, pressed: the
 * team's frame `ask` as the stage shows it, the `corner` as the frame names
 * it, and whether its boundaries move `alone` (⌥) — only the dividers that
 * meet there — or with the boundaries linked to them. */
export interface CornerGestureAsk {
  workspaceId: string;
  team: string;
  ask: FrameAsk;
  corner: Corner;
  alone: boolean;
}

/** The tile of `source`, of `team`'s frame open on `workspaceId`'s stage,
 * pressed by its header to be moved: the team's frame `ask` as the stage
 * shows it. */
export interface MoveGestureAsk {
  workspaceId: string;
  team: string;
  ask: FrameAsk;
  source: string;
}

/** What a press's picture is of any kind: the frame of `ask` the stage
 * shows while the gesture lasts, with the grid's box's properties of the
 * lines riding the gesture's by a share of their way (`rides`) and the
 * dividers the gesture moves (`lines`) — as `riddenFrame` lays them, none
 * for a move — on `workspaceId`'s stage. */
interface PinnedBase extends StageFrame {
  workspaceId: string;
  rides: readonly LineProperty[];
  lines: readonly GestureLine[];
}

/** A divider's press's picture: the divider's `track`, and the frames a
 * minimize of each way's side would leave — `after.before` of the side
 * before the divider, `after.after` of the side after it — each tile with
 * its cells. */
export interface PinnedDivider extends PinnedBase {
  kind: "divider";
  track: Track;
  after: { before: Frame; after: Frame };
}

/** A corner's press's picture: the corner's two tracks (`corner`), and the
 * frame a minimize of the side of each entry of its `past` would leave, in
 * that order — each tile with its cells. */
export interface PinnedCorner extends PinnedBase {
  kind: "corner";
  corner: CornerTrack;
  after: readonly Frame[];
}

/** A move's press's picture: the `zones` of the tile moved, laid in the
 * frame they bring — the stage as it stood at the press, each tile with its
 * cells. */
export interface PinnedMove extends PinnedBase {
  kind: "move";
  zones: Zones;
}

/** The picture of a press that rides tracks: a divider's, or a corner's. */
export type PinnedTrack = PinnedDivider | PinnedCorner;

/** The press's picture, pinned while the gesture lasts: a divider's, a
 * corner's, or a move's. */
export type PinnedGesture = PinnedTrack | PinnedMove;

export interface StageGesture {
  /** The gesture began on the divider `ask` names: the hold up at once,
   * and the press's picture asked for. A gesture that lasts is replaced. */
  start(ask: GestureAsk): void;
  /** The gesture let go `travel` px along its axis from the press: its
   * item of the team's shape asked, the picture and the hold kept while
   * waiting for the result. */
  release(travel: number): Promise<void>;
  /** The gesture called off: nothing asked, the picture and the hold go. */
  cancel(): void;
  /** The divider `ask` names double-clicked: its split's parts asked
   * equal. */
  equalize(ask: GestureAsk): Promise<void>;
  /** The gesture began on the corner `ask` names: the hold up at once, and
   * the press's picture asked for. A gesture that lasts is replaced. */
  startCorner(ask: CornerGestureAsk): void;
  /** The corner's gesture let go `travel` from the press, across and down:
   * its item of the team's shape asked, the picture and the hold kept while
   * waiting for the result. */
  releaseCorner(travel: Travel): Promise<void>;
  /** The corner `ask` names double-clicked: the splits of both its
   * boundaries asked equal. */
  equalizeCorner(ask: CornerGestureAsk): Promise<void>;
  /** The tile `ask` names began to be moved by its header: the hold up at
   * once, and its zones asked for. A gesture that lasts is replaced. */
  startMove(ask: MoveGestureAsk): void;
  /** The move let go `aim`ed where it was — at a zone, or at none: a
   * release that lays tiles anew asked to move the tile there, the picture
   * and hold kept for a bounded wait. A current move can still answer
   * after the hold goes. A cancelled or superseded move answers null. */
  releaseMove(aim: MoveAim | null, selectionIsCurrent?: () => boolean): Promise<ShapeResult | null>;
  /** The press's picture pinned — the same object until it changes; null
   * with none. */
  getSnapshot(): PinnedGesture | null;
  /** Whether a gesture holds every terminal's size: from its start until
   * it ends. */
  held(): boolean;
  /** Be told of each change of the picture pinned or of the hold. */
  subscribe(listener: () => void): () => void;
  /** The runtime is going: nothing is asked, pinned or held after. */
  dispose(): void;
}

export interface StageGestureDeps {
  /** The arrangement's door a press's track is asked through. */
  track: typeof arrangementTrack;
  /** The frame door the press's picture is laid through. */
  frame: typeof arrangementFrame;
  /** The arrangement's door a moved tile's zones are asked through. */
  zones: typeof arrangementZones;
  /** Where a release and a double-click are asked, as items of the team's
   * shape. */
  stage: Pick<StageActions, "shape">;
  /** The stage's last measure: the area the track and the frames are asked
   * at. */
  measure: Pick<StageMeasures, "current">;
}

/** What was pressed — a divider, a corner or a tile's header — of the team
 * `ask` frames, on `workspaceId`'s stage. */
type Pressing = GestureAsk | CornerGestureAsk | MoveGestureAsk;

/** What a move asks of the zones door. */
type MoveAsk = { kind: "move" } & ZonesAsk;

/** A gesture that lasts: its number — an answer asked for another is
 * dropped — what was pressed, what its door is asked of it (`press`): the
 * track door, or a move's the zones door — and the press's picture once it
 * is pinned. */
interface Live {
  at: number;
  ask: Pressing;
  press: PressAsk | MoveAsk;
  pinned: PinnedGesture | null;
}

/** What the divider `ask` names asks of the track door, at `area`. */
const trackAskOf = (ask: GestureAsk, area: StageArea): TrackAsk => ({ frame: ask.ask, area, between: ask.between, alone: ask.alone });

/** What the corner `ask` names asks of the track door, at `area`: the
 * corner by its own dividers (`cornerOwn`). */
const cornerAskOf = (ask: CornerGestureAsk, area: StageArea): CornerAsk => ({
  frame: ask.ask,
  area,
  ...cornerOwn(ask.corner),
  alone: ask.alone,
});

/** The press's picture of `pressed` over the team `ask` frames, on
 * `workspaceId`'s stage, of its `frames`: the frame of `ask`, then those of
 * its `afterSides`, in their order — of the kind `pressed` is. */
function pinnedOf(pressed: Pressed, [shown, ...after]: readonly Frame[], { workspaceId, ask }: Pressing): PinnedGesture {
  switch (pressed.kind) {
    case "divider":
      return { kind: "divider", workspaceId, ask, ...riddenFrame(shown, pressed), track: pressed, after: { before: after[0], after: after[1] } };
    case "corner":
      return { kind: "corner", workspaceId, ask, ...cornerRidden(shown, pressed), corner: pressed, after };
  }
}

/** The press's picture `pinned` if it is pinned on `workspaceId`'s stage;
 * null otherwise. */
export function pinnedOn(pinned: PinnedGesture | null, workspaceId: string): PinnedGesture | null {
  return pinned !== null && pinned.workspaceId === workspaceId ? pinned : null;
}

/** The frame `ws`'s stage shows: the press's picture of a gesture while
 * one is pinned there, else its frame as `frames` holds it. */
export function shownFrame(frames: Pick<StageFrames, "of">, gesture: Pick<StageGesture, "getSnapshot">, ws: Workspace, view: WorkspaceView | undefined): StageFrame | null {
  return pinnedOn(gesture.getSnapshot(), ws.id) ?? frames.of(ws, view);
}

export function createStageGesture({ track, frame, zones, stage, measure }: StageGestureDeps): StageGesture {
  let live: Live | null = null;
  let generation = 0;
  let disposed = false;
  const listeners = new Set<() => void>();

  /** `next` the gesture that lasts, telling the listeners. */
  const become = (next: Live | null) => {
    if (next === live) return;
    live = next;
    for (const listener of [...listeners]) listener();
  };

  /** Whether the gesture numbered `at` still lasts. */
  const lasts = (at: number) => live !== null && live.at === at;

  /** The stage's area as last measured; none, logged, before any measure. */
  const areaFor = (what: string): StageArea | null => {
    const area = measure.current()?.area ?? null;
    if (area === null) log.warn("web:stage", `${what}: no stage measured`);
    return area;
  };

  /** The press's picture of `gesture` asked of its door and pinned while
   * the gesture lasts — or the gesture ended on a door's fault, logged. */
  async function pin(gesture: Live): Promise<void> {
    const { press } = gesture;
    if (press.kind === "move") {
      const { kind, ...asked } = press;
      await pinMove(gesture, asked);
      return;
    }
    await pinTrack(gesture, press);
  }

  /** The press's picture of a move, `gesture`: its zones asked as `asked`
   * says — one answer of one state, the picture of the press in it — and
   * pinned while the gesture lasts. */
  async function pinMove(gesture: Live, asked: ZonesAsk): Promise<void> {
    const { at, ask } = gesture;
    const laid = await zones(asked);
    if (!lasts(at)) return;
    if (laid.kind === "fault") {
      log.warn("web:stage", `a move's gesture over ${ask.team} was not pinned, the zones failed: ${JSON.stringify(laid.fault)}`);
      become(null);
      return;
    }
    become({ ...gesture, pinned: { kind: "move", workspaceId: ask.workspaceId, ask: ask.ask, frame: laid.zones.frame, rides: [], lines: [], zones: laid.zones } });
  }

  /** The press's picture of a divider or a corner, `gesture`, asked for
   * until what it rides (`press`) and the frames come of one state. */
  async function pinTrack(gesture: Live, press: PressAsk): Promise<void> {
    const { at, ask } = gesture;
    for (;;) {
      const laid = await track(press);
      if (!lasts(at)) return;
      if (laid.kind === "fault") {
        log.warn("web:stage", `a ${press.kind}'s gesture over ${ask.team} was not pinned, the track failed: ${JSON.stringify(laid.fault)}`);
        become(null);
        return;
      }
      const pressed = laid.track;
      const asks = [ask.ask, ...afterSides(pressed).map((side) => minimizedAsk(ask.ask, side))];
      const framed = await frame(asks, press.area);
      if (!lasts(at)) return;
      if (framed.kind === "fault") {
        logFrameFault(`a ${press.kind}'s gesture over ${ask.team} was not pinned`, framed.fault);
        become(null);
        return;
      }
      if (framed.framed.rev !== pressed.rev) continue;
      become({ ...gesture, pinned: pinnedOf(pressed, framed.framed.frames, ask) });
      return;
    }
  }

  /** A gesture begun on what `ask` names, its door asked `pressAt` the
   * stage's area: the one that lasted replaced. */
  function begin(ask: Pressing, pressAt: (area: StageArea) => PressAsk | MoveAsk): void {
    if (disposed) return;
    generation += 1;
    const area = areaFor(`a gesture over ${ask.team} did not start`);
    if (area === null) {
      become(null);
      return;
    }
    const gesture: Live = { at: generation, ask, press: pressAt(area), pinned: null };
    become(gesture);
    void pin(gesture);
  }

  /** Release the picture and terminal hold together when the write finishes
   * or its answer takes too long. A header move still needs the actual
   * outcome to give the keyboard back. */
  async function shaped(gesture: Live, intent: Intent, moveSelectionIsCurrent?: () => boolean): Promise<ShapeResult | null> {
    const ask: ShapeAsk = moveSelectionIsCurrent
      ? { intent, asker: "divider", moveSelectionIsCurrent }
      : { intent, asker: "divider" };
    let answered: ShapeResult | null;
    let result: Promise<ShapeResult>;
    try {
      result = stage.shape(gesture.ask.workspaceId, gesture.ask.team, ask);
      answered = await stageReply(result);
    } finally {
      if (live === gesture) become(null);
    }
    return intent.kind === "move" ? result : answered;
  }

  /** A double-click on what `ask` names: `intentAt` the stage's area asked
   * as an item of its team's shape from a divider, nothing pinned or
   * held. */
  async function doubled(ask: Pressing, intentAt: (area: StageArea) => Intent): Promise<void> {
    if (disposed) return;
    const area = areaFor(`a double-click over ${ask.team} asked nothing`);
    if (area === null) return;
    await stage.shape(ask.workspaceId, ask.team, { intent: intentAt(area), asker: "divider" });
  }

  return {
    start(ask) {
      begin(ask, (area) => ({ kind: "divider", ...trackAskOf(ask, area) }));
    },
    async release(travel) {
      const gesture = live;
      if (gesture === null) return;
      const { pinned, press } = gesture;
      if (pinned?.kind !== "divider" || press.kind !== "divider") {
        become(null);
        return;
      }
      const { kind, ...asked } = press;
      await shaped(gesture, releaseIntent(pinned.track, asked, travel));
    },
    cancel() {
      generation += 1;
      become(null);
    },
    async equalize(ask) {
      await doubled(ask, (area) => ({ kind: "equalize", track: trackAskOf(ask, area) }));
    },
    startCorner(ask) {
      begin(ask, (area) => ({ kind: "corner", ...cornerAskOf(ask, area) }));
    },
    async releaseCorner(travel) {
      const gesture = live;
      if (gesture === null) return;
      const { pinned, press } = gesture;
      if (pinned?.kind !== "corner" || press.kind !== "corner") {
        become(null);
        return;
      }
      const { kind, ...asked } = press;
      await shaped(gesture, cornerReleaseIntent(pinned.corner, asked, travel));
    },
    async equalizeCorner(ask) {
      await doubled(ask, (area) => ({ kind: "equalizeCorner", corner: cornerAskOf(ask, area) }));
    },
    startMove(ask) {
      begin(ask, (area) => ({ kind: "move", frame: ask.ask, area, source: ask.source }));
    },
    async releaseMove(aim, selectionIsCurrent) {
      const gesture = live;
      if (gesture === null) return null;
      const { pinned, press } = gesture;
      if (pinned?.kind !== "move" || press.kind !== "move" || aim?.lands.kind !== "moves") {
        become(null);
        return null;
      }
      const { kind, ...asked } = press;
      const current = () => !disposed && generation === gesture.at && (selectionIsCurrent?.() ?? true);
      const result = await shaped(gesture, { kind: "move", zones: asked, target: aim.target, how: aim.how }, current);
      return current() ? result : null;
    },
    getSnapshot: () => live?.pinned ?? null,
    held: () => live !== null,
    subscribe(listener) {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
    dispose() {
      if (disposed) return;
      disposed = true;
      live = null;
      listeners.clear();
    },
  };
}
