import { errorMessage } from "@keepdeck/plugin-api";
import { log } from "../ipc/log";
import type { usageReported } from "../ipc/usageBooking";

/** They are told of this often at most. */
const TELL_EVERY_MS = 10_000;
/** Midnight of every zone lies between two of these. */
const QUARTER_HOUR_MS = 15 * 60_000;

/** When the panes' agents reported, on its way to where it is kept on which
 * days one was used: at once, or together with what follows on one just told.
 * Of each quarter hour one instant, which is enough to know any day by, so
 * that a long file read at the start is no thousand of them. */
export function createReportTimes(tell: typeof usageReported): { heard(at: number): void; dispose(): void } {
  /** By their quarter hour. */
  let waiting = new Map<number, number>();
  /** By the clock that is never set. */
  let last = -Infinity;
  let timer: ReturnType<typeof setTimeout> | undefined;

  function tellNow(): void {
    timer = undefined;
    last = performance.now();
    const told = waiting;
    waiting = new Map();
    tell([...told.values()]).catch((error: unknown) => {
      log.warn("web:usage", `when agents reported was not told: ${errorMessage(error)}`);
      // They go with the next ones.
      waiting = new Map([...told, ...waiting]);
    });
  }

  return {
    heard(at) {
      // One that is no number would take the others with it on the way.
      if (!Number.isFinite(at)) return;
      waiting.set(Math.floor(at / QUARTER_HOUR_MS), at);
      timer ??= setTimeout(tellNow, Math.max(0, last + TELL_EVERY_MS - performance.now()));
    },
    dispose: () => clearTimeout(timer),
  };
}
