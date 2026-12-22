import { useSyncExternalStore } from "react";
import { useRuntimePart } from "../runtimeContext";
import { refusalOf, tasksEnableStatus } from "./enableStatus";

/** Whether the boards are on, as the page's feed was last told — live. An
 * Off in progress keeps them on until every board has let go. */
export function useBoardsOn(): boolean {
  const { feed } = useRuntimePart("tasks");
  return useSyncExternalStore(feed.subscribe, feed.on);
}

/** Why the last turn-on of the boards failed — live, null when none did. */
export function useTasksEnableRefusal(): string | null {
  return refusalOf(useSyncExternalStore(tasksEnableStatus.subscribe, tasksEnableStatus.last, tasksEnableStatus.last));
}
