import { useEffect, useState } from "react";
import { useTransient } from "@keepdeck/terminal-kit";
import type { HoleCalls } from "../../app/terminalSurface";
import type { SessionId } from "../../ipc/generated/lifecycle/SessionId";
import { holeStatusWords, lossLeft, NOTICE_MS, saysLost, type CopyRefusal, type HoleStatus } from "../../presentation/terminal/holeStatus";

/** That `of`'s history lost lines, and how much longer it is to be said, in
 * milliseconds. */
interface LossNotice {
  of: SessionId;
  left: number;
}

/** What `session`'s hole says of its terminal, if anything, as the surface
 * tells it: each kept with the session it was told of, so the hole never
 * says it of another terminal shown in its place. A copy refused, a place not
 * reached and a history that lost lines are said for their while, a place not
 * reached for a whole one more each time it is told, the loss counting only
 * the time it is the one said: behind either of the others it waits, unless
 * the history is wiped or the hole shows another terminal first. How long a
 * frame may take is the terminal's to judge, and is not timed here. */
export function useHoleStatus(session: SessionId): {
  words: string | null;
  told: Pick<HoleCalls, "late" | "unreadable" | "unreached" | "lost" | "copied">;
} {
  const [lateOf, setLateOf] = useState<SessionId | null>(null);
  const [unreadableOf, setUnreadableOf] = useState<SessionId | null>(null);
  const [loss, setLoss] = useState<LossNotice | null>(null);
  const [copy, showCopy] = useTransient<{ of: SessionId; refused: CopyRefusal | null }>(NOTICE_MS);
  const [unreachedOf, showUnreached] = useTransient<SessionId>(NOTICE_MS);
  // Dropped, not only left unsaid: a loss of a terminal shown before would
  // wait here for it to be shown again.
  if (loss !== null && loss.of !== session) setLoss(null);
  const status: HoleStatus = {
    refused: copy?.of === session ? copy.refused : null,
    unreached: unreachedOf === session,
    lost: loss?.of === session,
    unreadable: unreadableOf === session,
    late: lateOf === session,
  };
  const said = saysLost(status);
  useEffect(() => {
    if (!said || loss === null) return undefined;
    const since = performance.now();
    // One told anew before this is cleared has its own while to come.
    const timer = window.setTimeout(() => setLoss((now) => (now === loss ? null : now)), loss.left);
    return () => {
      window.clearTimeout(timer);
      const left = lossLeft(loss.left, since, performance.now());
      // One over, or told anew, keeps nothing of this while.
      setLoss((now) => (now === loss ? { ...loss, left } : now));
    };
  }, [said, loss]);
  return {
    words: holeStatusWords(status),
    told: {
      late: (late) => setLateOf(late ? session : null),
      unreadable: (unreadable) => setUnreadableOf(unreadable ? session : null),
      unreached: () => showUnreached(session),
      lost: (lost) => setLoss(lost ? { of: session, left: NOTICE_MS } : null),
      copied: (refused) => showCopy({ of: session, refused }),
    },
  };
}
