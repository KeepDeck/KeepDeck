import type { Ref } from "react";
import { DIALOG_WORDS } from "../../presentation/tasks";
import { RemoveButton } from "../../ui/RemoveButton";
import { KeyWords } from "./TaskRef";

const LINE = {
  /** Over the content, in a box: it takes the person. */
  alarm: { className: "tasks__error", role: "alert" },
  /** The same, of what the board mends by itself. */
  neutral: { className: "tasks__notice", role: "status" },
  /** Under the field it is about. */
  field: { className: "tasks__field-refusal", role: "alert" },
} as const;

/** What the board has to say, in a line of its own; `onDismiss` puts it
 * away, for one that does not go by itself. */
export function BoardLine({ tone, words, onDismiss, lineRef }: { tone: keyof typeof LINE; words: string; onDismiss?(): void; lineRef?: Ref<HTMLParagraphElement> }) {
  const { className, role } = LINE[tone];
  return (
    <p ref={lineRef} className={`${className} kd-selectable`}>
      <span role={role}>
        <KeyWords text={words} />
      </span>
      {onDismiss && <RemoveButton size="sm" label={DIALOG_WORDS.dismiss} onClick={onDismiss} keepsFocus />}
    </p>
  );
}
