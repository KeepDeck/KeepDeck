import { useSyncExternalStore } from "react";
import { useRuntimePart } from "./runtimeContext";
import type { UsageRepairFeed, UsageRepairSnapshot } from "./usageRepairFeed";

/** What was counted twice, and deciding on it. */
export function useUsageRepair(): { snapshot: UsageRepairSnapshot; feed: UsageRepairFeed } {
  const feed = useRuntimePart("usageRepair");
  return { snapshot: useSyncExternalStore(feed.subscribe, feed.getSnapshot), feed };
}
