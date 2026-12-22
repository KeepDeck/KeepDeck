import { useContext } from "react";
import { StatusRing } from "@keepdeck/ui-kit/StatusRing";
import { taskKeysIn } from "../../presentation/tasks";
import { TaskLink, TaskRefs } from "./TaskLink";

/** A task's key in a text: a door to the task, or the text it is. */
export function TaskRef({ refKey }: { refKey: string }) {
  const task = useContext(TaskRefs)?.refOf(refKey);
  if (!task) return <>{refKey}</>;
  return (
    <TaskLink id={task.id} className="tasks__ref" placeClassName="tasks__ref-place" label={task.label}>
      <span className="tasks__ref-ring kd-inert">
        <StatusRing {...task.ring} />
      </span>
      {task.id}
    </TaskLink>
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
