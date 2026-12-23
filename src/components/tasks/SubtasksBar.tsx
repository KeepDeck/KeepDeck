import { StatusBar } from "@keepdeck/ui-kit/StatusBar";
import { pictureProps } from "@keepdeck/ui-kit/pictureProps";
import type { SubtasksProgress } from "../../presentation/tasks/taskRowView";

/** How far the tasks right under one have come, drawn one way wherever a task
 * is a row or an agent is on it: a bar and its count, one picture to a reader. */
export function SubtasksBar({ progress }: { progress: SubtasksProgress }) {
  return (
    <span className="tasks__subtasks" {...pictureProps(progress.label)}>
      <StatusBar parts={progress.parts} label={progress.label} decorative className="tasks__subtasks-bar" />
      {progress.count}
    </span>
  );
}
