import type { ReactNode } from "react";
import { Dropdown, StatusRing } from "@keepdeck/ui-kit";
import type { TaskPriority } from "../../ipc/generated/tasks/TaskPriority";
import type { TaskStatus } from "../../ipc/generated/tasks/TaskStatus";
import { FIELD_WORDS, pickedPriority, pickedStatus, type AgentAt, type TaskDetailView } from "../../presentation/tasks";
import { PickField } from "../../ui/PickField";
import { HolderLine } from "./HolderDot";
import { KeyWords } from "./TaskRef";

/** What a person changes most of the open task, on one line: what may be
 * picked is the transition table's answer, carried in the view. */
export function CardKeys({
  view,
  agentAt,
  canGo,
  onGoToPane,
  onMove,
  onPriority,
  onPickAssignee,
  refusal,
  children,
}: {
  view: TaskDetailView;
  agentAt(role: string): AgentAt;
  canGo: boolean;
  onGoToPane(paneId: string): void;
  onMove(taskId: string, to: TaskStatus): void;
  onPriority(taskId: string, priority: TaskPriority): void;
  onPickAssignee(): void;
  /** Why the last change of one of them was refused, drawn. */
  refusal: ReactNode;
  /** What a roomy card has with them. */
  children: ReactNode;
}) {
  return (
    <div className="tasks__card-keys">
      <dl className="tasks__keys">
        <div className="tasks__key">
          <dt className="tasks__prop-label">{FIELD_WORDS.status}</dt>
          <dd>
            <Dropdown
              key={view.assignmentV}
              ariaLabel={FIELD_WORDS.status}
              options={view.statusOptions.map((option) => ({
                value: option.value,
                disabled: option.refusal !== null,
                label: (
                  <span className="tasks__status-choice">
                    <StatusRing {...option.ring} />
                    {option.label}
                  </span>
                ),
              }))}
              notes={view.statusNotes.map(({ of, heading, words }) => ({
                of,
                words: (
                  <>
                    {heading !== null && <b>{heading}: </b>}
                    <KeyWords text={words} />
                  </>
                ),
              }))}
              maxHeight={Infinity}
              value={view.status}
              onChange={(value) => {
                const to = pickedStatus(view.status, value, view.statusOptions);
                if (to !== null) onMove(view.id, to);
              }}
              variant="inline"
            />
          </dd>
        </div>
        <div className="tasks__key">
          <dt className="tasks__prop-label">{FIELD_WORDS.assignee}</dt>
          <dd className="tasks__holding">
            {view.picksAssignee ? <PickField name={FIELD_WORDS.assignee} value={view.assignee} look="inline" onOpen={onPickAssignee} /> : view.assignee}
            {view.agent !== null && <HolderLine holder={agentAt(view.agent)} canGo={canGo} onGo={onGoToPane} />}
          </dd>
        </div>
        <div className="tasks__key">
          <dt className="tasks__prop-label">{FIELD_WORDS.priority}</dt>
          <dd>
            <Dropdown
              key={view.assignmentV}
              ariaLabel={FIELD_WORDS.priority}
              options={view.priorityOptions}
              value={view.priority}
              onChange={(value) => {
                const to = pickedPriority(view.priority, value, view.priorityOptions);
                if (to !== null) onPriority(view.id, to);
              }}
              variant="inline"
            />
          </dd>
        </div>
      </dl>
      {refusal}
      {children}
    </div>
  );
}
