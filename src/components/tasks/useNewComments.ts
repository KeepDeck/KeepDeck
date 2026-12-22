import { useState } from "react";
import { seenAfter, unseenBelow, type TaskDetailView } from "../../presentation/tasks";

/**
 * What was said below while the reader was elsewhere on the card: the
 * greatest comment seen, held while the card is open. The rules are
 * `newComments.ts`; the list says when it stands at its foot, and shows
 * the first new comment when the reader asks for it.
 */
export function useNewComments({ comments, detailsRead }: Pick<TaskDetailView, "comments" | "detailsRead">) {
  const [atFoot, setAtFoot] = useState(false);
  const [held, setHeld] = useState<number | null>(null);
  const [revealKey, setRevealKey] = useState<string | null>(null);
  // Risen in the render the comment arrives in: at the foot it is never
  // announced, not even for one frame.
  const seen = seenAfter(held, comments, { detailsRead, atFoot });
  if (seen !== held) setHeld(seen);
  const news = unseenBelow(comments, seen);
  return {
    news,
    revealKey,
    onFootChange: setAtFoot,
    open: () => {
      if (!news) return;
      setHeld(seenAfter(seen, comments, { detailsRead, atFoot: true }));
      setRevealKey(news.row);
    },
  };
}
