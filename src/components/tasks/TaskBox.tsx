import { useId, useRef, type ReactNode, type RefObject } from "react";
import { StatusRing } from "@keepdeck/ui-kit/StatusRing";
import { HANDOFF_BOX, useFocusHandoff } from "@keepdeck/ui-kit/useFocusHandoff";
import type { TaskBoxView } from "../../presentation/tasks/taskRowView";
import { BAR_TIP_DELAY_MS } from "../../ui/TipButton";
import { Tooltip, type CardOpener } from "../../ui/Tooltip";
import { Holder } from "./RowMarks";
import { SubtasksBar } from "./SubtasksBar";

/**
 * A sign that stands for tasks, and the box of them it shows where the
 * pointer rests on it: one for a list's row and a pane's header. Each is
 * opened by a press. The box is the pointer's alone, but for a sign with an
 * opener (see [`Tooltip`]): in a list the sign's own press leads the keyboard
 * to the same tasks on the card.
 */
export function TaskBoxTip({
  view,
  onOpen,
  className,
  by,
  giveBack,
  children,
}: {
  /** Null while the sign stands for no more than it says: no box. */
  view: TaskBoxView | null;
  onOpen(id: string): void;
  className?: string;
  by?: RefObject<HTMLElement | null>;
  giveBack?(): void;
  children: ReactNode | ((opener: CardOpener) => ReactNode);
}) {
  return (
    <Tooltip hold scrolls tipClassName="tasks__box" className={className} by={by} giveBack={giveBack} tip={view && <TaskBox view={view} onOpen={onOpen} />} delayMs={BAR_TIP_DELAY_MS}>
      {children}
    </Tooltip>
  );
}

function TaskBox({ view, onOpen }: { view: TaskBoxView; onOpen(id: string): void }) {
  const headId = useId();
  // One that goes from the box under the keyboard leaves it in the box.
  const ref = useRef<HTMLDivElement | null>(null);
  useFocusHandoff(ref);
  return (
    <div ref={ref} role="group" {...HANDOFF_BOX} aria-labelledby={headId} className="tasks__box-list">
      <p id={headId} className="tasks__box-head">
        {view.head}
      </p>
      {view.rows.map((row) => (
        <button key={row.id} type="button" tabIndex={-1} className="tasks__link-open" onClick={() => onOpen(row.id)}>
          <StatusRing {...row.ring} untitled />
          <code className="tasks__row-id">{row.id}</code>
          <span className="tasks__row-title" dir="auto">
            {row.title}
          </span>
          {row.progress && <SubtasksBar progress={row.progress} untitled />}
          {row.holder && <Holder holder={row.holder} untitled />}
        </button>
      ))}
    </div>
  );
}
