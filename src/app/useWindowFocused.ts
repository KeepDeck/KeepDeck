import { useSyncExternalStore } from "react";
import { isWindowFocused, subscribeWindowFocus } from "./windowFocus";

/** Whether the app window has the OS's focus (windowFocus), read again on
 * each change — for a view that says something only while the person is
 * in the window. */
export function useWindowFocused(): boolean {
  return useSyncExternalStore(subscribeWindowFocus, isWindowFocused);
}
