import { StatusBar } from "@keepdeck/ui-kit/StatusBar";
import { pictureProps } from "@keepdeck/ui-kit/pictureProps";
import type { SubtasksProgress } from "../../presentation/tasks/taskRowView";

/** How far the tasks right under one have come, drawn one way wherever a task
 * is a row or an agent is on it: a bar and its count, one picture to a reader.
 * `untitled`: it stands in a card of the app's own, and the browser's tip would
 * be a second one. */
export function SubtasksBar({ progress, untitled = false }: { progress: SubtasksProgress; untitled?: boolean }) {
  return (
    <span className="tasks__subtasks" {...pictureProps(progress.label)} {...(untitled && { title: undefined })}>
      <StatusBar parts={progress.parts} label={progress.label} decorative className="tasks__subtasks-bar" />
      {progress.count}
    </span>
  );
}
