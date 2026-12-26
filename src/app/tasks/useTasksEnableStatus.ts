import { useSyncExternalStore } from "react";
import { refusalOf, tasksEnableStatus } from "./enableStatus";

/** Why the boards did not open, the last time they were asked to — live, null when none did. */
export function useTasksEnableRefusal(): string | null {
  return refusalOf(useSyncExternalStore(tasksEnableStatus.subscribe, tasksEnableStatus.last, tasksEnableStatus.last));
}
