import { useEffect, useSyncExternalStore } from "react";
import type { StatsTab } from "../domain/usage/statsTabs";
import type { UsageQuestion } from "../ipc/generated/usage/UsageQuestion";
import { streakOf } from "../presentation/stats/usageQuestions";
import { useRuntimePart } from "./runtimeContext";
import type { UsageFeed, UsageFeedSnapshot } from "./usageFeed";

/** The figures that answer `questions` on `tab`, kept up to date while the
 * caller is mounted: at once those the tab was answered last. The same array
 * for the same questions. */
export function useUsageFigures(tab: StatsTab, questions: readonly UsageQuestion[]): UsageFeedSnapshot {
  return useFeed(useRuntimePart("usageFeed"), tab, questions);
}

const STREAK: readonly UsageQuestion[] = [{ kind: "streak" }];

/** On how many days in a row an agent was used; null until that is known. It
 * has a feed of its own, for it is asked for beside whichever tab is open. */
export function useStreak(): number | null {
  const { reply } = useFeed(useRuntimePart("streakFeed"), "streak", STREAK);
  return streakOf(reply)?.found.days ?? null;
}

/** The feed's one reader. */
function useFeed<Key extends string>(feed: UsageFeed<Key>, view: Key, questions: readonly UsageQuestion[]): UsageFeedSnapshot {
  useEffect(() => feed.look(view, questions), [feed, view, questions]);
  // Told of the view that is left before the next one is looked at.
  useEffect(() => () => feed.look(view, []), [feed, view]);
  return useSyncExternalStore(feed.subscribe, () => feed.getSnapshot(view));
}
