import { useState } from "react";
import type { LimitsStanding } from "../ipc/generated/limits/LimitsStanding";
import { windowQuestions, type WindowQuestion } from "../presentation/stats/limitRows";

/** What to ask of the limits' windows as they stand now, held against what
 * was asked last: the same array while there is nothing to ask anew. */
export function useWindowQuestions(limits: LimitsStanding | null): readonly WindowQuestion[] {
  const [asked, setAsked] = useState<readonly WindowQuestion[]>([]);
  const next = windowQuestions(limits, asked);
  if (next !== asked) setAsked(next);
  return next;
}
