import { useState } from "react";
import { useMeasure } from "../../app/tasks/useMeasure";
import type { LabelMeasure } from "../../ipc/generated/tasks/LabelMeasure";
import { labelDraftAfter, labelSendableAs } from "../../presentation/tasks";

/**
 * The field that adds a label to the open task: its draft, measured by the
 * board as it is typed, and the add. Whether there is something to add, and
 * what a finished add leaves in the field, are `composer.ts`'s rules.
 */
export function useLabelAdd(
  taskId: string,
  measure: (text: string) => Promise<LabelMeasure>,
  /** Resolves to whether the label landed. */
  add: (taskId: string, label: string) => Promise<boolean>,
) {
  const [draft, setDraft] = useState("");
  const measured = useMeasure(draft, measure);
  return {
    draft,
    type: setDraft,
    submit: () => {
      if (!labelSendableAs(measured)) return;
      void add(taskId, draft).then((landed) => setDraft((current) => labelDraftAfter(current, draft, landed)));
    },
  };
}
