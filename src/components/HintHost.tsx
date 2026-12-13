import { useSyncExternalStore } from "react";
import type { HintChannel } from "../app/hintChannel";
import { hintText } from "../presentation/hints";

/** The page's one place for a hint over the deck: a live region that is
 * always there, so a screen reader says each hint as it comes, and the hint
 * shown now in it. It draws; the channel holds what is shown and for how
 * long. */
export function HintHost({ channel }: { channel: Pick<HintChannel, "subscribe" | "current"> }) {
  const hint = useSyncExternalStore(channel.subscribe, channel.current);
  return (
    <div className="hint-host" role="status">
      {hint !== null && <div className="hint-host__hint">{hintText(hint)}</div>}
    </div>
  );
}
