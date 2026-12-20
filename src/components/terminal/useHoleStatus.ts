import { useState } from "react";
import { useTransient } from "@keepdeck/terminal-kit";
import type { HoleCalls } from "../../app/terminalSurface";
import type { SessionId } from "../../ipc/generated/lifecycle/SessionId";
import { holeStatusWords, NOTICE_MS, type CopyRefusal } from "../../presentation/terminal/holeStatus";

/** What `session`'s hole says of its terminal, if anything, as the surface
 * tells it: each kept with the session it was told of, so the hole never
 * says it of another terminal shown in its place. A copy refused and a
 * history that lost lines are said for their while; how long a frame may
 * take is the terminal's to judge, and is not timed here. */
export function useHoleStatus(session: SessionId): {
  words: string | null;
  told: Pick<HoleCalls, "late" | "unreadable" | "lost" | "copied">;
} {
  const [lateOf, setLateOf] = useState<SessionId | null>(null);
  const [unreadableOf, setUnreadableOf] = useState<SessionId | null>(null);
  const [lostOf, showLostOf] = useTransient<SessionId | null>(NOTICE_MS);
  const [copy, showCopy] = useTransient<{ of: SessionId; refused: CopyRefusal | null }>(NOTICE_MS);
  return {
    words: holeStatusWords({
      refused: copy?.of === session ? copy.refused : null,
      lost: lostOf === session,
      unreadable: unreadableOf === session,
      late: lateOf === session,
    }),
    told: {
      late: (late) => setLateOf(late ? session : null),
      unreadable: (unreadable) => setUnreadableOf(unreadable ? session : null),
      lost: (lost) => showLostOf(lost ? session : null),
      copied: (refused) => showCopy({ of: session, refused }),
    },
  };
}
