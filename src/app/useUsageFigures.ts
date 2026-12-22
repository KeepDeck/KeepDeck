import { useEffect, useSyncExternalStore } from "react";
import type { StatsTab } from "../domain/usage/statsTabs";
import type { UsageQuestion } from "../ipc/generated/usage/UsageQuestion";
import { useRuntimePart } from "./runtimeContext";
import type { UsageFeedSnapshot } from "./usageFeed";

/** The figures that answer `questions` on `tab`, kept up to date while the
 * caller is mounted: at once those the tab was answered last. The same array
 * for the same questions. */
export function useUsageFigures(tab: StatsTab, questions: readonly UsageQuestion[]): UsageFeedSnapshot {
  const feed = useRuntimePart("usageFeed");
  useEffect(() => feed.look(tab, questions), [feed, tab, questions]);
  // Told of the tab that is left before the next one is looked at.
  useEffect(() => () => feed.look(tab, []), [feed, tab]);
  return useSyncExternalStore(feed.subscribe, () => feed.getSnapshot(tab));
}
