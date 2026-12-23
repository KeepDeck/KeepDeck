import { pictureProps } from "@keepdeck/ui-kit/pictureProps";
import type { AgentAt, HolderView, PriorityMarkView } from "../../presentation/tasks";
import { HolderDot } from "./HolderDot";

/** What a dense list says of a task in marks and not in words: a row's, and
 * a line's in the list of subtasks alike. */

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
 * dash of a task nobody has. `untitled`: it stands under a tip of
 * the app's own, and the browser's would be a second one. */
export function Holder({ holder, agent = null, untitled = false }: { holder: HolderView; agent?: AgentAt | null; untitled?: boolean }) {
  return holder.mark ? (
    <span className="tasks__row-who tasks__row-who--none" {...pictureProps(holder.name)} {...(untitled && { title: undefined })}>
      {holder.mark}
    </span>
  ) : (
    <span className="tasks__row-who kd-one-line" title={untitled ? undefined : holder.name}>
      {agent && <HolderDot holder={agent} />}
      {holder.name}
    </span>
  );
}
