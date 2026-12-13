/**
 * What the stage's layout says when it does not do what was asked: one
 * sentence per way. The arrangement's machine and the page's doors to it hand
 * over codes, never English; every surface that tells a person of one says
 * these words.
 */
import type { FrameRefusal } from "../ipc/generated/arrangement/FrameRefusal";

/** Why no frames came, as the code these words read: the frame door's
 * refusal, by its code, or no answer from the door at all. Presentation does
 * not import the door's own FrameFault (ipc/arrangement.ts); the app hands
 * that over as this, and the compiler holds it to this shape there. */
export type FrameFaultCode = { kind: "refused"; why: FrameRefusal } | { kind: "unreachable" };

/** The door's refusals, each in its own words — keyed by every code the door
 * has, so a new code from Rust does not compile until it is worded. */
const REFUSED: Record<FrameRefusal["kind"], string> = {
  noChrome: "Nothing changed — the layout is not ready yet. Try again in a moment.",
};

/** What the stage's layout says when its frames do not come — one sentence
 * per way: the door's refusal, by its code, and no answer at all. The code
 * itself goes to the log, so no answer points there. */
export function frameFaultText(fault: FrameFaultCode): string {
  switch (fault.kind) {
    case "refused":
      return REFUSED[fault.why.kind];
    case "unreachable":
      return "Nothing changed — the layout did not answer. KeepDeck's log says why.";
  }
}
