import { useSyncExternalStore } from "react";
import type { LimitsStanding } from "../ipc/generated/limits/LimitsStanding";
import { useRuntimePart } from "./runtimeContext";

/** How the providers' limits stand now, with the instant that was judged at;
 * null as long as that is not known. */
export function useLimits(): LimitsStanding | null {
  const limits = useRuntimePart("limits");
  return useSyncExternalStore(limits.subscribe, limits.getSnapshot);
}
