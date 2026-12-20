import { useState } from "react";
import type { HoleCalls } from "../../app/terminalSurface";
import type { SessionId } from "../../ipc/generated/lifecycle/SessionId";
import { lateFrameWords } from "../../presentation/terminal/lateFrame";

/** What `session`'s hole says of its late frame, if anything, as its view
 * tells it: kept with the session it was told of, so the hole never says it
 * of another terminal shown in its place. How long a frame may take is the
 * terminal's to judge: nothing is timed here. */
export function useLateFrame(session: SessionId): { words: string | null; told: HoleCalls["late"] } {
  const [lateOf, setLateOf] = useState<SessionId | null>(null);
  return { words: lateFrameWords(lateOf === session), told: (late) => setLateOf(late ? session : null) };
}
