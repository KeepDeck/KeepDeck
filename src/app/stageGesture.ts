/**
 * A divider's gesture over the stage, as the page holds it: the one owner of
 * what the stage shows and what the terminals hold while it lasts.
 *
 * - The gesture starts: every terminal's size is held at once
 *   (`Layout.held`), and the divider's track is asked of the arrangement
 *   as its press (`arrangementTrack`, the kind `divider`), then the frames
 *   of the press at the stage's area, each tile with the cells its hole
 *   holds there — the team as the stage shows it, and as a minimize of each
 *   way's side would leave it. The two
 *   are taken only when they are of one state of the machine (the same
 *   `rev`); else both are asked again, while the gesture lasts. An answer
 *   asked for a gesture that is over — cancelled, or another begun — is
 *   dropped. A refusal of either door, no answer, or the tracks of
 *   another kind of press, is logged with its code: no gesture, the hold
 *   let go.
 * - Once both are in, the press's picture is pinned: the stage shows it
 *   (`shownFrame`), the gesture's line and the lines inside the parts it
 *   moves riding it (`riddenFrame`), in place of the frame of the deck — a
 *   member who came since stands off it — until the gesture ends.
 * - Released: what the release asks is the track's to say
 *   (`releaseIntent`) — past a way's least size, the members of that way's
 *   side minimized as the machine's step; anywhere else, the divider
 *   resized by the boundary's travel. Either is an item of the team's
 *   shape, asked from a divider
 *   (`stage.shape`); the picture and the hold stay until it has ended — its
 *   view written once the frame of the state it made is in — and then go
 *   together, in one change. Released before both were in, it is cancelled.
 * - Cancelled: nothing is asked; the picture and the hold go.
 * - A double-click asks its split's parts equal, as an item of the team's
 *   shape: nothing is pinned or held for it.
 */
import type { Workspace, WorkspaceView } from "../domain/deck";
import type { arrangementFrame, arrangementTrack } from "../ipc/arrangement";
import type { Between } from "../ipc/generated/arrangement/Between";
import type { Frame } from "../ipc/generated/arrangement/Frame";
import type { FrameAsk } from "../ipc/generated/arrangement/FrameAsk";
import type { PressAsk } from "../ipc/generated/arrangement/PressAsk";
import type { Track } from "../ipc/generated/arrangement/Track";
import type { TrackAsk } from "../ipc/generated/arrangement/TrackAsk";
import type { StageArea } from "../ipc/generated/terminal/StageArea";
import { log } from "../ipc/log";
import type { StageFrame } from "../presentation/stage/frameKey";
import { minimizedAsk } from "../presentation/stage/minimize";
import { riddenFrame, type LineProperty } from "../presentation/stage/stageCss";
import { releaseIntent } from "../presentation/stage/trackPoint";
import type { StageActions } from "./stageActions";
import { logFrameFault, type StageFrames } from "./stageFrames";
import type { StageMeasures } from "./stageMeasure";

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

/** The press's picture, pinned while the gesture lasts: the frame of `ask`
 * the gesture's line rides, with the grid's box's properties of the lines
 * riding it by a share of its way (`rides`, as `riddenFrame` lays them), on
 * `workspaceId`'s stage, the divider's `track`, and the frames a minimize
 * of each way's side would leave — `after.before` of the side before the
 * divider, `after.after` of the side after it — each tile with its cells. */
export interface PinnedGesture extends StageFrame {
  workspaceId: string;
  rides: readonly LineProperty[];
  track: Track;
  after: { before: Frame; after: Frame };
}

export interface StageGesture {
  /** The gesture began on the divider `ask` names: the hold up at once,
   * and the press's picture asked for. A gesture that lasts is replaced. */
  start(ask: GestureAsk): void;
  /** The gesture let go `travel` px along its axis from the press: its
   * item of the team's shape asked, the picture and the hold kept until it
   * has ended. */
  release(travel: number): Promise<void>;
  /** The gesture called off: nothing asked, the picture and the hold go. */
  cancel(): void;
  /** The divider `ask` names double-clicked: its split's parts asked
   * equal. */
  equalize(ask: GestureAsk): Promise<void>;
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
  /** Where a release and a double-click are asked, as items of the team's
   * shape. */
  stage: Pick<StageActions, "shape">;
  /** The stage's last measure: the area the track and the frames are asked
   * at. */
  measure: Pick<StageMeasures, "current">;
}

/** A gesture that lasts: its number — an answer asked for another is
 * dropped — what was pressed, what the track door is asked of it
 * (`press`), and the press's picture once it is pinned. */
interface Live {
  at: number;
  ask: GestureAsk;
  press: PressAsk;
  pinned: PinnedGesture | null;
}

/** What the divider `ask` names asks of the track door, at `area`. */
const trackAskOf = (ask: GestureAsk, area: StageArea): TrackAsk => ({ frame: ask.ask, area, between: ask.between, alone: ask.alone });

/** The press's picture `pinned` if it is pinned on `workspaceId`'s stage;
 * null otherwise. */
export function pinnedOn(pinned: PinnedGesture | null, workspaceId: string): PinnedGesture | null {
  return pinned !== null && pinned.workspaceId === workspaceId ? pinned : null;
}

/** The frame `ws`'s stage shows: the press's picture of a divider's gesture
 * while one is pinned there, else its frame as `frames` holds it. */
export function shownFrame(frames: Pick<StageFrames, "of">, gesture: Pick<StageGesture, "getSnapshot">, ws: Workspace, view: WorkspaceView | undefined): StageFrame | null {
  return pinnedOn(gesture.getSnapshot(), ws.id) ?? frames.of(ws, view);
}

export function createStageGesture({ track, frame, stage, measure }: StageGestureDeps): StageGesture {
  let live: Live | null = null;
  let started = 0;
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

  /** The press's picture of `gesture` asked for until the track and the
   * frames come of one state, and pinned while the gesture lasts — or the
   * gesture ended on a door's fault, logged. */
  async function pin(gesture: Live): Promise<void> {
    const { at, ask } = gesture;
    for (;;) {
      const laid = await track(gesture.press);
      if (!lasts(at)) return;
      if (laid.kind === "fault") {
        log.warn("web:stage", `a divider's gesture over ${ask.team} was not pinned, the track failed: ${JSON.stringify(laid.fault)}`);
        become(null);
        return;
      }
      const pressed = laid.track;
      if (pressed.kind !== "divider") {
        log.warn("web:stage", `a divider's gesture over ${ask.team} was not pinned, the track door answered a ${pressed.kind}'s tracks`);
        become(null);
        return;
      }
      const { before, after } = pressed;
      const asks = [ask.ask, minimizedAsk(ask.ask, before.side), minimizedAsk(ask.ask, after.side)];
      const framed = await frame(asks, gesture.press.area);
      if (!lasts(at)) return;
      if (framed.kind === "fault") {
        logFrameFault(`a divider's gesture over ${ask.team} was not pinned`, framed.fault);
        become(null);
        return;
      }
      if (framed.framed.rev !== pressed.rev) continue;
      const [shown, beforeLeft, afterLeft] = framed.framed.frames;
      const { frame: ridden, rides } = riddenFrame(shown, pressed);
      const pinned: PinnedGesture = {
        workspaceId: ask.workspaceId,
        ask: ask.ask,
        frame: ridden,
        rides,
        track: pressed,
        after: { before: beforeLeft, after: afterLeft },
      };
      become({ ...gesture, pinned });
      return;
    }
  }

  return {
    start(ask) {
      if (disposed) return;
      started += 1;
      const area = areaFor(`a divider's gesture over ${ask.team} did not start`);
      if (area === null) {
        become(null);
        return;
      }
      const gesture: Live = { at: started, ask, press: { kind: "divider", ...trackAskOf(ask, area) }, pinned: null };
      become(gesture);
      void pin(gesture);
    },
    async release(travel) {
      const gesture = live;
      if (gesture === null) return;
      const { pinned } = gesture;
      if (pinned === null) {
        become(null);
        return;
      }
      const intent = releaseIntent(pinned.track, trackAskOf(gesture.ask, gesture.press.area), travel);
      try {
        await stage.shape(gesture.ask.workspaceId, gesture.ask.team, { intent, asker: "divider" });
      } finally {
        if (live === gesture) become(null);
      }
    },
    cancel() {
      become(null);
    },
    async equalize(ask) {
      if (disposed) return;
      const area = areaFor(`a divider's double-click over ${ask.team} asked nothing`);
      if (area === null) return;
      await stage.shape(ask.workspaceId, ask.team, { intent: { kind: "equalize", track: trackAskOf(ask, area) }, asker: "divider" });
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
