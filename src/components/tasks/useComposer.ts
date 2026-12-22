import { useState } from "react";
import { useMeasure } from "../../app/tasks/useMeasure";
import type { CappedField } from "../../ipc/generated/tasks/CappedField";
import type { Measure } from "../../ipc/generated/tasks/Measure";
import { EMPTY_COMPOSER, beginSendAs, composerSendable, finishSend, measuredCount, typeDraft } from "../../presentation/tasks";

/**
 * The comment field of the open task: its draft, measured by the board as it
 * is typed, and the send. What may be sent, and what a finished send may
 * clear, are the composer's own rules (`composer.ts`); this holds the state
 * between them.
 */
export function useComposer(
  taskId: string,
  measure: (field: CappedField, text: string) => Promise<Measure>,
  /** Resolves to whether the comment was accepted. */
  comment: (taskId: string, body: string) => Promise<boolean>,
) {
  const [composer, setComposer] = useState(EMPTY_COMPOSER);
  const measured = useMeasure(composer.draft, (text) => measure("comment", text));
  const sendable = composerSendable(composer, measured);
  return {
    draft: composer.draft,
    type: (text: string) => setComposer((current) => typeDraft(current, text)),
    sendable,
    count: measuredCount(measured),
    send: () => {
      const begun = beginSendAs(composer, sendable);
      if (!begun) return;
      setComposer(begun.state);
      void comment(taskId, begun.body).then((accepted) => setComposer((current) => finishSend(current, accepted)));
    },
  };
}
