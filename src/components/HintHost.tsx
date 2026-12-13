import { useSyncExternalStore } from "react";
import type { HintChannel } from "../app/hintChannel";
import { hintView, type Plaque } from "../presentation/hints";
import { Button } from "../ui/Button";

/** The page's one place for a hint over the deck: a live region that is
 * always there, so a screen reader says each hint as it comes, and the hint
 * shown now in it — its words, a pane named by `nameOf`, and its Undo when
 * it has one, which asks `onUndo` of the plaque it takes back. It draws;
 * the channel holds what is shown and for how long. */
export function HintHost({
  channel,
  nameOf,
  onUndo,
}: {
  channel: Pick<HintChannel, "subscribe" | "current">;
  nameOf: (workspaceId: string, paneId: string) => string | null;
  onUndo: (plaque: Plaque) => void;
}) {
  const hint = useSyncExternalStore(channel.subscribe, channel.current);
  const view = hint === null ? null : hintView(hint, nameOf);
  const undo = view?.undo ?? null;
  return (
    <div className="hint-host" role="status">
      {view !== null && (
        // A press of the Undo — the one part of a hint that takes a pointer
        // — leaves the focus where it is: the keyboard stays in the agent
        // it was in, as a click on the stage's chrome keeps it.
        <div className="hint-host__hint" onMouseDown={(event) => event.preventDefault()}>
          <span className="hint-host__text">{view.text}</span>
          {undo !== null && (
            <Button size="sm" variant="ghost" className="hint-host__undo" onClick={() => onUndo(undo.plaque)}>
              {undo.label}
            </Button>
          )}
        </div>
      )}
    </div>
  );
}
