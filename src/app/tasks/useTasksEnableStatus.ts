import { useSyncExternalStore } from "react";
import { useRuntimePart } from "../runtimeContext";

/** Whether the boards are on, as the page's feed was last told — live. An
 * Off in progress keeps them on until every board has let go. */
export function useBoardsOn(): boolean {
  const { feed } = useRuntimePart("tasks");
  return useSyncExternalStore(feed.subscribe, feed.on);
}
