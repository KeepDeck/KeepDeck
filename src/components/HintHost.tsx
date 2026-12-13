import { useSyncExternalStore } from "react";
import type { HintChannel } from "../app/hintChannel";
import { hintView, type Hint } from "../presentation/hints";
import { Button } from "../ui/Button";

/** The page's one place for a hint over the deck: a live region that is
 * always there, so a screen reader says each hint as it comes, and the hint
 * shown now in it — its words, a pane named by `nameOf`, and its Undo when
 * it has one, which asks `onUndo` of the hint. It draws; the channel holds
 * what is shown and for how long. */
export function HintHost({
  channel,
  nameOf,
  onUndo,
}: {
  channel: Pick<HintChannel, "subscribe" | "current">;
  nameOf: (workspaceId: string, paneId: string) => string | null;
  onUndo: (hint: Hint) => void;
}) {
  const hint = useSyncExternalStore(channel.subscribe, channel.current);
  const view = hint === null ? null : hintView(hint, nameOf);
  return (
    <div className="hint-host" role="status">
      {hint !== null && view !== null && (
        <div className="hint-host__hint">
          <span className="hint-host__text">{view.text}</span>
          {view.undo !== null && (
            <Button size="sm" variant="ghost" className="hint-host__undo" onClick={() => onUndo(hint)}>
              {view.undo}
            </Button>
          )}
        </div>
      )}
    </div>
  );
}
