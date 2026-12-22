import { useId, useRef, useState } from "react";
import { useMeasure } from "../../app/tasks/useMeasure";
import type { CappedField } from "../../ipc/generated/tasks/CappedField";
import type { Measure } from "../../ipc/generated/tasks/Measure";
import {
  FIELD_WORDS,
  NEW_TASK_WORDS,
  formNow,
  type FormPick,
  type NewTaskFormView,
  type TaskDraft,
} from "../../presentation/tasks";
import { Button } from "../../ui/Button";
import { PickField } from "../../ui/PickField";
import { Segmented } from "@keepdeck/ui-kit/Segmented";
import { PickWindow } from "./PickWindow";

interface NewTaskFormProps {
  view: NewTaskFormView;
  /** A capped field as it is typed, as the board measures it. */
  measure(field: CappedField, text: string): Promise<Measure>;
  onCreate(draft: TaskDraft): void;
  /** The task is on its way: the control waits. */
  creating: boolean;
  onCancel(): void;
  /** The field whose window is open, or null. */
  pick: FormPick | null;
  onOpenPick(pick: FormPick): void;
  onClosePick(): void;
}

/** The person's own door onto the board: they name the work and, if they
 * want, who does it. Nothing here delivers anything. No × of its own: the
 * dialog's is right above it, and two stacked read as a mistake — Cancel,
 * + Task again and Escape put the form away. */
export function NewTaskForm({ view, measure, onCreate, creating, onCancel, pick, onOpenPick, onClosePick }: NewTaskFormProps) {
  const [draft, setDraft] = useState(view.draft);
  // Touched once the board has measured something the person typed: until
  // then the answer held is still the one for the title they had not begun.
  const typed = useRef(false);
  const title = useMeasure(draft.title, async (text) => {
    const touched = typed.current;
    return { touched, measure: await measure("title", text) };
  });
  const body = useMeasure(draft.body, (text) => measure("body", text));
  const now = formNow({
    draft,
    underEpic: view.underEpic,
    title: title?.measure ?? null,
    body,
    titleTouched: title?.touched ?? false,
    sending: creating,
  });
  const countId = useId();
  const picked = view.picked(draft);
  // What a pick changes in the draft: the board hears of it at Create.
  const pickOf: Record<FormPick, (value: string) => void> = {
    epic: (parent) => setDraft({ ...draft, parent }),
    assignee: (assignee) => setDraft({ ...draft, assignee }),
  };
  return (
    <aside className="tasks__detail tasks__compose" aria-label={NEW_TASK_WORDS.panel} aria-busy={now.busy}>
      {/* The fields scroll; the actions do not — a Create button that has
          to be scrolled to is a form that looks like it cannot be sent. */}
      <div className="tasks__compose-body">
      <h3 className="tasks__detail-title">{NEW_TASK_WORDS.panel}</h3>
      <p className="tasks__muted">{NEW_TASK_WORDS.intro}</p>
      <span className="tasks__prop-label">{FIELD_WORDS.kind}</span>
      <Segmented
        ariaLabel={FIELD_WORDS.kind}
        options={view.kindOptions}
        value={draft.kind}
        onChange={(kind) => setDraft({ ...draft, kind })}
      />
      <span className="tasks__prop-label">{FIELD_WORDS.title}</span>
      <div className="tasks__field">
        <input
          className="form__input"
          aria-label={FIELD_WORDS.title}
          aria-describedby={`${countId}-problem ${countId}-title`}
          dir="auto"
          value={draft.title}
          onChange={(e) => {
            typed.current = true;
            setDraft({ ...draft, title: e.target.value });
          }}
          autoFocus
        />
        <div className="tasks__field-foot">
          <span id={`${countId}-problem`} className={now.titleProblem?.className}>
            {now.titleProblem?.text}
          </span>
          <span id={`${countId}-title`} className={now.titleCount?.className}>
            {now.titleCount?.text}
          </span>
        </div>
      </div>
      <span className="tasks__prop-label">{FIELD_WORDS.brief}</span>
      <div className="tasks__field">
        <textarea
          className="form__input tasks__composer"
          aria-label={FIELD_WORDS.brief}
          placeholder={view.bodyPlaceholder}
          aria-describedby={`${countId}-body`}
          value={draft.body}
          onChange={(e) => setDraft({ ...draft, body: e.target.value })}
        />
        <span id={`${countId}-body`} className={now.bodyCount?.className}>
          {now.bodyCount?.text}
        </span>
      </div>
      {now.epicShown && (
        <>
          <span className="tasks__prop-label">{FIELD_WORDS.epic}</span>
          {view.picksEpic(draft) ? (
            <PickField name={FIELD_WORDS.epic} value={picked.epic} look="field" onOpen={() => onOpenPick("epic")} />
          ) : (
            <span className="dropdown-text">{picked.epic}</span>
          )}
        </>
      )}
      <span className="tasks__prop-label">{FIELD_WORDS.status}</span>
      <Segmented
        ariaLabel={FIELD_WORDS.status}
        options={view.statusOptions}
        value={draft.status}
        onChange={(status) => setDraft({ ...draft, status })}
      />
      <span className="tasks__prop-label">{FIELD_WORDS.priority}</span>
      <Segmented
        ariaLabel={FIELD_WORDS.priority}
        options={view.priorityOptions}
        value={draft.priority}
        onChange={(priority) => setDraft({ ...draft, priority })}
      />
      <span className="tasks__prop-label">{FIELD_WORDS.assignee}</span>
      <PickField name={FIELD_WORDS.assignee} value={picked.assignee} look="field" onOpen={() => onOpenPick("assignee")} />
      <p className="tasks__muted">{view.addressHint}</p>
      </div>
      {pick !== null && (
        <PickWindow
          key={pick}
          view={view.palette(pick, draft)}
          refusal={null}
          onPick={(value) => {
            pickOf[pick](value);
            return Promise.resolve(true);
          }}
          onClose={onClosePick}
        />
      )}
      <div className="tasks__composer-actions tasks__compose-actions">
        <Button variant="secondary" onClick={onCancel}>
          {NEW_TASK_WORDS.cancel}
        </Button>
        <Button variant="primary" onClick={() => onCreate(draft)} disabled={!now.canCreate}>
          {NEW_TASK_WORDS.create}
        </Button>
      </div>
    </aside>
  );
}
