import { createContext, useContext } from "react";
import { StatusRing } from "@keepdeck/ui-kit/StatusRing";
import { taskKeysIn, type TaskRefView } from "../../presentation/tasks";
import { BAR_TIP_DELAY_MS } from "../../ui/TipButton";
import { Tooltip } from "../../ui/Tooltip";

/** What the open card's texts ask of the board, and where a press goes. By a
 * context, so a change of the board draws the keys again and parses no text. */
export const TaskRefs = createContext<{
  refOf(key: string): TaskRefView | null;
  onOpen(taskId: string, pressed: HTMLElement): void;
} | null>(null);

/** A task's key in a text: a door to the task, or the text it is. */
export function TaskRef({ refKey }: { refKey: string }) {
  const refs = useContext(TaskRefs);
  const task = refs?.refOf(refKey);
  if (!refs || !task) return <>{refKey}</>;
  return (
    <Tooltip
      className="tasks__ref-place"
      delayMs={BAR_TIP_DELAY_MS}
      tip={
        <>
          <span className="tasks__tip-line">{task.facts}</span>
          <span className="tasks__tip-title kd-two-lines">{task.title}</span>
        </>
      }
    >
      <button type="button" className="tasks__ref" data-task={task.id} aria-label={task.label} onClick={(e) => refs.onOpen(task.id, e.currentTarget)}>
        <span className="tasks__ref-ring kd-inert">
          <StatusRing {...task.ring} />
        </span>
        {task.id}
      </button>
    </Tooltip>
  );
}

/** A line of the activity: plain words, the keys in them doors. */
export function TaskLine({ text }: { text: string }) {
  const keys = taskKeysIn(text);
  return (
    <>
      {keys.map(({ key, from, to }, at) => (
        <span key={from}>
          {text.slice(at === 0 ? 0 : keys[at - 1].to, from)}
          <TaskRef refKey={key} />
          {at === keys.length - 1 && text.slice(to)}
        </span>
      ))}
      {keys.length === 0 && text}
    </>
  );
}
