/**
 * A chip's preview, as the page holds it: while the person's pointer rests
 * on a chip of the tray, the frame a show of its agent would lay — the view
 * the show would make asked of the show itself (`stage.showAsk`), with the
 * view the team stands in now as `was`, so the frame the door lays says
 * which tiles change.
 *
 * Nothing is kept: each hover asks the door again. An answer is taken only
 * for the ask that asked it; one that comes after the pointer left, after
 * the next hover, or after a write of the deck changed what the show would
 * lay is dropped, and the preview shown goes down with each of these too.
 * A write of the deck is asked about again as it comes — its agents' titles
 * and the deck's journal write it all the time: one that leaves what the
 * show would lay as it was (the same `frameKey`, `was` with it) keeps the
 * preview and the answer on its way; one that changes it asks the door
 * anew. The door's fault is logged, and shows nothing.
 */
import type { arrangementFrame } from "../ipc/arrangement";
import type { Frame } from "../ipc/generated/arrangement/Frame";
import type { FrameAsk } from "../ipc/generated/arrangement/FrameAsk";
import { frameKey } from "../presentation/stage/frameKey";
import type { DeckStore } from "./deckStore";
import type { StageActions } from "./stageActions";
import { logFrameFault } from "./stageFrames";

/** What the preview draws: the frame a show of `pane`, in `workspaceId`,
 * would lay. */
export interface ChipPreview {
  workspaceId: string;
  pane: string;
  frame: Frame;
}

export interface TrayPreview {
  /** The pointer came onto the chip of `paneId`: the preview shown goes
   * down, and the frame its show would lay is asked for. */
  enter(workspaceId: string, paneId: string): void;
  /** The pointer left the chip: the preview goes down, and an answer still
   * on its way is dropped. */
  leave(): void;
  /** The preview shown — the same object until it changes; null with none. */
  getSnapshot(): ChipPreview | null;
  /** Be told of each change of the preview shown. */
  subscribe(listener: () => void): () => void;
  /** The runtime is going: nothing is asked or shown after. */
  dispose(): void;
}

export interface TrayPreviewDeps {
  /** Where the view a show would make is asked. */
  stage: Pick<StageActions, "showAsk">;
  /** The frame door the preview is laid through. */
  door: typeof arrangementFrame;
  /** The deck, whose every write asks again what the show would lay. */
  deck: Pick<DeckStore, "subscribe">;
}

/** The chip the pointer rests on, and the key of what its show was last
 * asked to lay (`frameKey`) — null for a pane the deck does not have. */
interface Hovered {
  workspaceId: string;
  paneId: string;
  key: string | null;
}

const keyOf = (ask: FrameAsk | null) => (ask === null ? null : frameKey(ask));

export function createTrayPreview({ stage, door, deck }: TrayPreviewDeps): TrayPreview {
  /** The ask now: each enter, leave and change of what the show would lay
   * moves it on, so an answer asked for an earlier one is dropped. */
  let asking = 0;
  let hovered: Hovered | null = null;
  let shown: ChipPreview | null = null;
  let disposed = false;
  const listeners = new Set<() => void>();

  /** Show `next` in place of the preview shown, telling the listeners. */
  const show = (next: ChipPreview | null) => {
    if (next === shown) return;
    shown = next;
    for (const listener of [...listeners]) listener();
  };

  /** The frame `ask` — a show of `paneId`'s — lays, asked for the ask
   * `at`, and shown only while that ask lasts. */
  async function lay(at: number, workspaceId: string, paneId: string, ask: FrameAsk): Promise<void> {
    const answer = await door([ask]);
    if (disposed) return;
    if (answer.kind === "fault") {
      logFrameFault(`the preview of a show of ${paneId} was not laid`, answer.fault);
      return;
    }
    const [frame] = answer.framed.frames;
    if (at !== asking || frame === undefined) return;
    show({ workspaceId, pane: paneId, frame });
  }

  /** The preview down, and what a show of `paneId` would lay (`ask`)
   * asked of the door: an answer to an earlier ask dropped. */
  function begin(workspaceId: string, paneId: string, ask: FrameAsk | null): void {
    asking += 1;
    hovered = { workspaceId, paneId, key: keyOf(ask) };
    show(null);
    if (ask !== null) void lay(asking, workspaceId, paneId, ask);
  }

  /** The deck written: what the show would lay asked again of the deck as
   * it stands — the same, and nothing changes; else asked anew. */
  const stopHearingDeck = deck.subscribe(() => {
    if (hovered === null) return;
    const ask = stage.showAsk(hovered.workspaceId, hovered.paneId);
    if (keyOf(ask) !== hovered.key) begin(hovered.workspaceId, hovered.paneId, ask);
  });

  return {
    enter(workspaceId, paneId) {
      if (!disposed) begin(workspaceId, paneId, stage.showAsk(workspaceId, paneId));
    },
    leave() {
      if (disposed) return;
      asking += 1;
      hovered = null;
      show(null);
    },
    getSnapshot: () => shown,
    subscribe(listener) {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
    dispose() {
      if (disposed) return;
      disposed = true;
      asking += 1;
      hovered = null;
      shown = null;
      listeners.clear();
      stopHearingDeck();
    },
  };
}
