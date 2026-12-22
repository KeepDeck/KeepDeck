import { pictureProps } from "@keepdeck/ui-kit/pictureProps";
import type { HolderView, PriorityMarkView } from "../../presentation/tasks";

/** What a dense list says of a task in marks and not in words: a row's, and
 * a line's in an epic's list alike. */

/** Its priority, as bars in the text's own ink: colour is state. */
export function PriorityMark({ mark }: { mark: PriorityMarkView }) {
  return (
    <span className={mark.className} {...pictureProps(mark.label)}>
      <i />
      <i />
      <i />
    </span>
  );
}

/** Who has it, or the dash of a task nobody has. */
export function Holder({ holder }: { holder: HolderView }) {
  return holder.mark ? (
    <span className="tasks__row-who tasks__row-who--none" {...pictureProps(holder.name)}>
      {holder.mark}
    </span>
  ) : (
    <span className="tasks__row-who kd-one-line" title={holder.name}>
      {holder.name}
    </span>
  );
}
