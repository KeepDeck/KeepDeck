import { useSyncExternalStore } from "react";
import type { CommentDraft } from "../../app/tasks/boardMemory";
import { useMeasure } from "../../app/tasks/useMeasure";
import type { CappedField } from "../../ipc/generated/tasks/CappedField";
import type { Measure } from "../../ipc/generated/tasks/Measure";
import { beginSendAs, composerSendable, finishSend, measuredCount, typeDraft } from "../../presentation/tasks";

/**
 * The comment field of the open task: its draft, measured by the board as it
 * is typed, and the send. What may be sent, and what a finished send may
 * clear, are the composer's own rules (`composer.ts`); the state between them
 * is `kept` above the card. An answer that comes when the card is on another
 * task finishes the draft it was sent from.
 */
export function useComposer(
  taskId: string,
  /** The draft of the task `taskId`. */
  kept: CommentDraft,
  measure: (field: CappedField, text: string) => Promise<Measure>,
  /** Resolves to whether the comment was accepted. */
  comment: (taskId: string, body: string) => Promise<boolean>,
) {
  const composer = useSyncExternalStore(kept.subscribe, kept.read);
  const measured = useMeasure(composer.draft, (text) => measure("comment", text));
  const sendable = composerSendable(composer, measured);
  return {
    draft: composer.draft,
    type: (text: string) => kept.change((current) => typeDraft(current, text)),
    sendable,
    count: measuredCount(measured),
    send: () => {
      const begun = beginSendAs(composer, sendable);
      if (!begun) return;
      kept.change(() => begun.state);
      void comment(taskId, begun.body).then((accepted) => kept.change((current) => finishSend(current, accepted)));
    },
  };
}
