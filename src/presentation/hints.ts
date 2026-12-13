/**
 * The hints the page shows for a while over the deck: what one is about, as
 * codes, what it says, and how long it stays. The one hint shown and its
 * timer are the hint channel's (app/hintChannel.ts); HintHost draws it.
 */
import { frameFaultText, type FrameFaultCode } from "./arrangementWords";

/** A hint the page shows for a while over the deck: what it is about, as
 * codes. One kind now — a view's action the frames kept back. */
export type Hint = { kind: "stageFailed"; fault: FrameFaultCode };

/** How long a hint stays, unless another takes its place first. */
export const HINT_SHOWN_MS = 8_000;

/** What a hint says. */
export function hintText(hint: Hint): string {
  switch (hint.kind) {
    case "stageFailed":
      return frameFaultText(hint.fault);
  }
}
