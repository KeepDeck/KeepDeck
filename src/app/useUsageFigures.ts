import { useEffect, useSyncExternalStore } from "react";
import type { UsageQuestion } from "../ipc/generated/usage/UsageQuestion";
import { useRuntimePart } from "./runtimeContext";
import type { UsageFeedSnapshot } from "./usageFeed";

/** The figures that answer `questions`, kept up to date while the caller is
 * mounted. The same array for the same questions. */
export function useUsageFigures(questions: readonly UsageQuestion[]): UsageFeedSnapshot {
  const feed = useRuntimePart("usageFeed");
  useEffect(() => feed.look(questions), [feed, questions]);
  useEffect(() => () => feed.look([]), [feed]);
  return useSyncExternalStore(feed.subscribe, feed.getSnapshot);
}
