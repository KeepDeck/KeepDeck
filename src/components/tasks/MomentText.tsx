import type { Moment } from "../../presentation/tasks";
import { BAR_TIP_DELAY_MS } from "../../ui/TipButton";
import { Tooltip } from "../../ui/Tooltip";

/** An age that can say its exact date: in its tip, and in its name to a
 * screen reader — a role that takes one, without the picture's `title`,
 * which would be a second tip. */
export function MomentText({ moment, className }: { moment: Moment; className?: string }) {
  return (
    <Tooltip tip={moment.date} delayMs={BAR_TIP_DELAY_MS} className={className}>
      <span role="img" aria-label={moment.said}>
        {moment.age}
      </span>
    </Tooltip>
  );
}
