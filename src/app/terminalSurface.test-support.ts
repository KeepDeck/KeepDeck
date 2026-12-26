import type { HoleCalls } from "./terminalSurface";

/** What a hole calls on, answered by nothing: for a case that clicks no link
 * and opens no find. */
export const NO_CALLS: HoleCalls = { open() {}, hint() {}, find() {}, found() {}, late() {}, unreadable() {}, unreached() {}, lost() {}, copied() {} };
