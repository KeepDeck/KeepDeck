import { useEffect, useState } from "react";
import { errorMessage } from "@keepdeck/plugin-api";
import type { LimitsPeaks } from "../ipc/generated/limits/LimitsPeaks";
import { limitsPeaks } from "../ipc/limits";
import { log } from "../ipc/log";
import { useLimits } from "./useLimits";

/** The limits' highest readings from one day to another, both included, by
 * their dates; null until they are read. Asked for again each time the limits
 * are told: a reading that came in is among them then, and so is what earlier
 * launches kept once that was read. */
export function useLimitsPeaks(from: string, to: string): LimitsPeaks | null {
  const days = `${from}/${to}`;
  const told = useLimits()?.number;
  const [read, setRead] = useState<{ days: string; peaks: LimitsPeaks | null } | null>(null);

  useEffect(() => {
    let current = true;
    limitsPeaks(from, to).then(
      (peaks) => {
        if (current) setRead({ days, peaks });
      },
      (error: unknown) => log.warn("web:limits", `the limits' highest readings cannot be read: ${errorMessage(error)}`),
    );
    return () => {
      current = false;
    };
  }, [from, to, days, told]);

  // Those of the week shown before are not this one's.
  return read?.days === days ? read.peaks : null;
}
