import { referencePress } from "../../presentation/tasks/referencePress";
import type { ApplicationController } from "../applicationController";
import type { DeckStore } from "../deckStore";
import type { BoardFeed } from "./boardFeed";

/** Opens what a terminal's text names, `key` as it stands there; what to say
 * at the click when nothing opens, else null. */
export type OpenReference = (key: string) => string | null;

/**
 * A task's number pressed in a terminal, any pane's or plugin's: a terminal
 * is pressed only while its project is on screen, so that is whose board
 * the number is of.
 */
export function createReferenceOpener(deps: {
  deck: Pick<DeckStore, "getSnapshot">;
  feed: Pick<BoardFeed, "view">;
  application: Pick<ApplicationController, "openTask">;
}): OpenReference {
  return (key) => {
    const project = deps.deck.getSnapshot().activeId;
    if (project === null) return null;
    const press = referencePress(key, deps.feed.view(project));
    if (press.kind === "say") return press.words;
    deps.application.openTask(project, key);
    return null;
  };
}
