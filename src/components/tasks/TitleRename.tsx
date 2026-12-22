import { useId } from "react";
import { useMeasure } from "../../app/tasks/useMeasure";
import type { CappedField } from "../../ipc/generated/tasks/CappedField";
import type { Measure } from "../../ipc/generated/tasks/Measure";
import { TASK_DETAIL_WORDS, measuredCount } from "../../presentation/tasks";
import { RenameInput } from "../../ui/RenameInput";
import type { InlineRename } from "../../ui/useInlineRename";

/** The open task's title under edit, with its count under it, as the board
 * measures what is typed. Mounted only while the title is edited, so a
 * card that is only read asks the board nothing. */
export function TitleRename({ rename, measure }: { rename: InlineRename; measure(field: CappedField, text: string): Promise<Measure> }) {
  const count = measuredCount(useMeasure(rename.inputProps.value, (text) => measure("title", text)));
  const countId = useId();
  return (
    <div className="tasks__field">
      <RenameInput
        rename={rename}
        className="tasks__detail-title-edit"
        label={TASK_DETAIL_WORDS.renameField}
        describedBy={countId}
        multiline
      />
      <span id={countId} className={count?.className}>
        {count?.text}
      </span>
    </div>
  );
}
