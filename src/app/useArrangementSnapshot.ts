import { useSyncExternalStore } from "react";
import type { Snapshot } from "../ipc/generated/arrangement/Snapshot";
import type { ArrangementFeed } from "./arrangementFeed";

/** The arrangement machine's last snapshot as the page heard it — each
 * team's shape, its ⋯'s items and what its Undo takes back — or null
 * before the first; a render on each one heard. */
export function useArrangementSnapshot(feed: Pick<ArrangementFeed, "subscribe" | "snapshot">): Snapshot | null {
  return useSyncExternalStore(feed.subscribe, feed.snapshot);
}
