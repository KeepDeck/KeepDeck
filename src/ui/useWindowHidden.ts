import { useSyncExternalStore } from "react";

const subscribe = (changed: () => void) => {
  document.addEventListener("visibilitychange", changed);
  return () => document.removeEventListener("visibilitychange", changed);
};
const hidden = () => document.hidden;

/** Whether the window is hidden — minimised, or wholly behind others: what
 * only decorates has nobody to move for. */
export function useWindowHidden(): boolean {
  return useSyncExternalStore(subscribe, hidden);
}
