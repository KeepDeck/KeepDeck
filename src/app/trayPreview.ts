/**
 * A chip's preview, as the page holds it: while the person's pointer rests
 * on a chip of the tray, the frame a show of its agent would lay — the view
 * the show would make asked of the show itself (`stage.showAsk`), with the
 * view the team stands in now as `was`, so the frame the door lays says
 * which tiles change.
 *
 * Nothing is kept: each hover asks the door again. An answer is taken only
 * for the hover that asked it; one that comes after the pointer left, after
 * the next hover, or after the deck was written — the view was asked of a
 * deck that is no more — is dropped, and the preview shown goes down with
 * each of these too. The door's fault is logged, and shows nothing.
 */
import type { arrangementFrame } from "../ipc/arrangement";
import type { Frame } from "../ipc/generated/arrangement/Frame";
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
  /** The deck, whose every write takes the preview down. */
  deck: Pick<DeckStore, "subscribe">;
}

export function createTrayPreview({ stage, door, deck }: TrayPreviewDeps): TrayPreview {
  /** The hover now: each enter, leave and write of the deck moves it on,
   * so an answer asked for an earlier one is dropped. */
  let hover = 0;
  let shown: ChipPreview | null = null;
  let disposed = false;
  const listeners = new Set<() => void>();

  /** Show `next` in place of the preview shown, telling the listeners. */
  const show = (next: ChipPreview | null) => {
    if (next === shown) return;
    shown = next;
    for (const listener of [...listeners]) listener();
  };

  /** The hover over: the preview down, and an answer on its way dropped. */
  const end = () => {
    hover += 1;
    show(null);
  };

  const stopHearingDeck = deck.subscribe(end);

  /** The frame a show of `paneId` would lay, asked for the hover `at`, and
   * shown only while that hover lasts. */
  async function lay(at: number, workspaceId: string, paneId: string): Promise<void> {
    const ask = stage.showAsk(workspaceId, paneId);
    if (ask === null) return;
    const answer = await door([ask]);
    if (disposed) return;
    if (answer.kind === "fault") {
      logFrameFault(`the preview of a show of ${paneId} was not laid`, answer.fault);
      return;
    }
    const [frame] = answer.framed.frames;
    if (at !== hover || frame === undefined) return;
    show({ workspaceId, pane: paneId, frame });
  }

  return {
    enter(workspaceId, paneId) {
      if (disposed) return;
      end();
      void lay(hover, workspaceId, paneId);
    },
    leave() {
      if (!disposed) end();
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
      hover += 1;
      shown = null;
      listeners.clear();
      stopHearingDeck();
    },
  };
}
