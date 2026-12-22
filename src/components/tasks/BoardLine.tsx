import { useEffect, useRef } from "react";
import { DIALOG_WORDS } from "../../presentation/tasks";
import { RemoveButton } from "../../ui/RemoveButton";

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
export function BoardLine({ tone, words, onDismiss }: { tone: keyof typeof LINE; words: string; onDismiss?(): void }) {
  const { className, role } = LINE[tone];
  const line = useRef<HTMLParagraphElement>(null);
  // Under a field at the card's edge it would come out of sight.
  useEffect(() => {
    if (tone === "field") line.current?.scrollIntoView({ block: "nearest" });
  }, [tone, words]);
  return (
    <p ref={line} className={`${className} kd-selectable`}>
      <span role={role}>{words}</span>
      {onDismiss && <RemoveButton size="sm" label={DIALOG_WORDS.dismiss} onClick={onDismiss} />}
    </p>
  );
}
