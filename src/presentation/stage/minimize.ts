import type { FrameAsk } from "../../ipc/generated/arrangement/FrameAsk";
import { onGrid } from "./frameKey";

/**
 * Whether a member of the team `ask` frames may be minimized: only while
 * more than one member is on the grid — minimizing the last would leave the
 * grid empty. A maximized member is one tile, but the others stay on the
 * grid behind it, so it may still be minimized.
 */
export function canMinimize(ask: FrameAsk): boolean {
  return onGrid(ask) > 1;
}
