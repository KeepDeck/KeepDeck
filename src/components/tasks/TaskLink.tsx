import { createContext, useContext, type ReactNode, type RefObject } from "react";
import type { CardShown, TaskRefView } from "../../presentation/tasks";
import { BAR_TIP_DELAY_MS } from "../../ui/TipButton";
import { Tooltip } from "../../ui/Tooltip";

/** What the links of the open card ask of the board, and where a press goes.
 * By a context, so a change of the board draws the keys in its texts again
 * and parses no text. */
export const TaskRefs = createContext<{
  refOf(key: string): TaskRefView | null;
  onOpen(taskId: string, pressed: HTMLElement, show?: CardShown): void;
  /** A task at a glance, drawn (`TaskGlance`). */
  glance(taskId: string): ReactNode;
  /** The card: a glance stands beside it. */
  card: RefObject<HTMLElement | null>;
} | null>(null);

/** THE link to a task on the open card: a press opens it, and the pointer
 * rested on it shows it at a glance. */
export function TaskLink({
  id,
  className,
  placeClassName,
  label,
  show,
  children,
}: {
  id: string;
  className: string;
  /** Class of the link's place, which the glance is shown for. */
  placeClassName?: string;
  /** Its name to a reader, when its words are not that. */
  label?: string;
  /** What of the task a press shows; its top, when it is not said. */
  show?: CardShown;
  children: ReactNode;
}) {
  const refs = useContext(TaskRefs);
  if (!refs) return <>{children}</>;
  return (
    <Tooltip className={placeClassName} hold tipClassName="tasks__glance" beside={refs.card} delayMs={BAR_TIP_DELAY_MS} tip={refs.glance(id)}>
      <button type="button" className={className} data-task={id} aria-label={label} onClick={(e) => refs.onOpen(id, e.currentTarget, show)}>
        {children}
      </button>
    </Tooltip>
  );
}
