import { referencePress } from "../../presentation/tasks/referencePress";
import type { ApplicationController } from "../applicationController";
import type { DeckStore } from "../deckStore";
import type { BoardFeed } from "./boardFeed";

/** Opens what a terminal's text names, `key` as it stands there; what to say
 * at the click when nothing opens, else null. */
export type OpenReference = (key: string) => string | null;

/**
 * A task's number pressed in a terminal, any pane's or plugin's: a terminal
 * is pressed only while its workspace is on screen, so that is whose board
 * the number is of.
 */
export function createReferenceOpener(deps: {
  deck: Pick<DeckStore, "getSnapshot">;
  feed: Pick<BoardFeed, "view">;
  application: Pick<ApplicationController, "openTask">;
  /** Whether the app offers a way into the boards (`tasksDoorOpen`). */
  offered(): boolean;
}): OpenReference {
  return (key) => {
    const ws = deps.deck.getSnapshot().activeId;
    if (ws === null) return null;
    const press = referencePress(key, deps.offered(), deps.feed.view(ws));
    if (press.kind === "say") return press.words;
    deps.application.openTask(ws, key);
    return null;
  };
}
