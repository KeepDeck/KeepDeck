import { pictureProps } from "@keepdeck/ui-kit/pictureProps";
import type { AgentAt, HolderView, PriorityMarkView } from "../../presentation/tasks";
import { HolderDot } from "./HolderDot";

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

/** Who has it, their agent's dot before the name when it is told of, or the
 * dash of a task nobody has. */
export function Holder({ holder, agent = null }: { holder: HolderView; agent?: AgentAt | null }) {
  return holder.mark ? (
    <span className="tasks__row-who tasks__row-who--none" {...pictureProps(holder.name)}>
      {holder.mark}
    </span>
  ) : (
    <span className="tasks__row-who kd-one-line" title={holder.name}>
      {agent && <HolderDot holder={agent} />}
      {holder.name}
    </span>
  );
}
