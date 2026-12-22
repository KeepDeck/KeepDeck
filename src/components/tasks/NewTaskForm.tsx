import { useId, useRef, type KeyboardEvent, type ReactNode } from "react";
import { useMeasure } from "../../app/tasks/useMeasure";
import type { CappedField } from "../../ipc/generated/tasks/CappedField";
import type { LabelMeasure } from "../../ipc/generated/tasks/LabelMeasure";
import type { Measure } from "../../ipc/generated/tasks/Measure";
import {
  FIELD_WORDS,
  NEW_TASK_WORDS,
  formNow,
  type AgentAt,
  type FormPick,
  type NewTaskFormView,
  type TaskDraft,
} from "../../presentation/tasks";
import { Button } from "../../ui/Button";
import { CloseIcon } from "../../ui/icons";
import { PickField } from "../../ui/PickField";
import { TipButton } from "../../ui/TipButton";
import { useCaretAtEnd } from "../../ui/useCaretAtEnd";
import { useGrowingField } from "../../ui/useGrowingField";
import { composes } from "@keepdeck/ui-kit/composing";
import { Segmented } from "@keepdeck/ui-kit/Segmented";
import { BoardLine } from "./BoardLine";
import { BlockersPickWindow } from "./BlockersPickWindow";
import { LabelPickWindow } from "./LabelPickWindow";
import { PickWindow } from "./PickWindow";

interface NewTaskFormProps {
  view: NewTaskFormView;
  /** The task being written, as it is kept above the dialog. */
  kept: TaskDraft;
  onChange(next: (now: TaskDraft) => TaskDraft): void;
  /** A capped field as it is typed, as the board measures it. */
  measure(field: CappedField, text: string): Promise<Measure>;
  /** A label as it is typed, as the board would keep it. */
  measureLabel(text: string): Promise<LabelMeasure>;
  /** Where a role of the team works. */
  agentAt(role: string): AgentAt;
  /** What the new task could wait on, under the epic picked; null when the
   * board would not say. */
  newBlockers(epic: string | null): Promise<readonly string[] | null>;
  /** The draft is to be made a task, as the form shows it. */
  onCreate(): void;
  /** The task is on its way: the control waits. */
  creating: boolean;
  /** Why the task was not made, or null. */
  refusal: string | null;
  onDismissRefusal(): void;
  /** What the panel says first (`saving`), drawn; the form covers the head. */
  lead: ReactNode;
  /** Put away, what is typed kept. */
  onLeave(): void;
  /** Put away for good, what is typed with it. */
  onDiscard(): void;
  /** The field whose window is open, or null. */
  pick: FormPick | null;
  onOpenPick(pick: FormPick): void;
  onClosePick(): void;
}

/** The person's own door onto the board: they name the work and, if they
 * want, who does it. Nothing here delivers anything. Its ×, Escape, + Task
 * again and a row put it away with what is typed kept; Discard and Create
 * are the two that end the draft. */
export function NewTaskForm({
  view,
  kept,
  onChange,
  measure,
  measureLabel,
  agentAt,
  newBlockers,
  onCreate,
  creating,
  refusal,
  onDismissRefusal,
  lead,
  onLeave,
  onDiscard,
  pick,
  onOpenPick,
  onClosePick,
}: NewTaskFormProps) {
  const { draft, leftOut } = view.read(kept);
  const change = (part: Partial<TaskDraft>) => onChange((now) => ({ ...now, ...part }));
  const titleField = useRef<HTMLTextAreaElement>(null);
  useGrowingField(titleField, draft.title);
  // Once, as it comes up: on what was typed before, to go on from its end.
  useCaretAtEnd(titleField, 1);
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
  const attachEmpty = view.attachEmpty(draft);
  // A press changes the draft: the board hears of it at Create, and until
  // then refuses nothing.
  const asWindow = {
    onPick: (value: string, chosen: boolean) => {
      if (pick !== null) onChange((before) => view.pick(before, pick, value, chosen));
      return Promise.resolve({ ok: true as const });
    },
    onClose: onClosePick,
  };
  /** ⌘Enter is Create's, wherever in the form it is pressed. A window over
   * the form is drawn elsewhere, but React hands its keys here too; and an
   * input method's own Enter picks its candidate. */
  const onKeyDown = (event: KeyboardEvent<HTMLElement>) => {
    if (event.key !== "Enter" || !event.metaKey || composes(event.nativeEvent) || pick !== null) return;
    event.preventDefault();
    if (now.canCreate) onCreate();
  };
  /** Why what was picked is not in the field, under it. */
  const left = (field: FormPick) => leftOut[field] !== undefined && <p className="tasks__muted">{leftOut[field]}</p>;
  return (
    <aside className="tasks__detail tasks__compose" aria-label={NEW_TASK_WORDS.panel} aria-busy={now.busy} onKeyDown={onKeyDown}>
      <div className="tasks__detail-head tasks__compose-head">
        <h3 className="tasks__detail-title">{view.title}</h3>
        <TipButton size="sm" tip={NEW_TASK_WORDS.closeTip} label={NEW_TASK_WORDS.close} onClick={onLeave}>
          <CloseIcon />
        </TipButton>
      </div>
      {/* The fields scroll; the actions do not — a Create button that has
          to be scrolled to is a form that looks like it cannot be sent. */}
      <div className="tasks__compose-body">
      {lead}
      <p className="tasks__muted">{NEW_TASK_WORDS.intro}</p>
      <span className="tasks__prop-label">{FIELD_WORDS.title}</span>
      <div className="tasks__field">
        <textarea
          ref={titleField}
          rows={1}
          className="form__input tasks__title-input"
          aria-label={FIELD_WORDS.title}
          aria-describedby={`${countId}-problem ${countId}-title`}
          dir="auto"
          value={draft.title}
          onChange={(e) => {
            typed.current = true;
            change({ title: e.target.value });
          }}
          onKeyDown={(event) => {
            // A title is one line, however many it wraps to.
            if (event.key === "Enter" && !composes(event.nativeEvent)) event.preventDefault();
          }}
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
          onChange={(e) => change({ body: e.target.value })}
        />
        <span id={`${countId}-body`} className={now.bodyCount?.className}>
          {now.bodyCount?.text}
        </span>
      </div>
      <span className="tasks__prop-label">{FIELD_WORDS.assignee}</span>
      <PickField name={FIELD_WORDS.assignee} value={picked.assignee} look="field" onOpen={() => onOpenPick("assignee")} />
      {left("assignee")}
      <p className="tasks__muted">{view.addressHint}</p>
      <span className="tasks__prop-label">{FIELD_WORDS.status}</span>
      <Segmented
        ariaLabel={FIELD_WORDS.status}
        options={view.statusOptions}
        value={draft.status}
        onChange={(status) => change({ status })}
      />
      <span className="tasks__prop-label">{FIELD_WORDS.kind}</span>
      <Segmented
        ariaLabel={FIELD_WORDS.kind}
        options={view.kindOptions}
        value={draft.kind}
        onChange={(kind) => change({ kind })}
      />
      {now.epicShown && (
        <>
          <span className="tasks__prop-label">{FIELD_WORDS.epic}</span>
          {view.picksEpic(draft) ? (
            <PickField name={FIELD_WORDS.epic} value={picked.epic} look="field" onOpen={() => onOpenPick("epic")} />
          ) : (
            <span className="dropdown-text">{picked.epic}</span>
          )}
          {left("epic")}
        </>
      )}
      <span className="tasks__prop-label">{FIELD_WORDS.priority}</span>
      <Segmented
        ariaLabel={FIELD_WORDS.priority}
        options={view.priorityOptions}
        value={draft.priority}
        onChange={(priority) => change({ priority })}
      />
      <span className="tasks__prop-label">{FIELD_WORDS.labels}</span>
      <PickField name={FIELD_WORDS.labels} value={picked.label} look="field" onOpen={() => onOpenPick("label")} />
      <span className="tasks__prop-label">{FIELD_WORDS.blockedBy}</span>
      <PickField name={FIELD_WORDS.blockedBy} value={picked["blocked-by"]} look="field" onOpen={() => onOpenPick("blocked-by")} />
      {left("blocked-by")}
      <span className="tasks__prop-label">{FIELD_WORDS.artifacts}</span>
      {attachEmpty === null ? (
        <PickField name={FIELD_WORDS.artifacts} value={picked.artifact} look="field" onOpen={() => onOpenPick("artifact")} />
      ) : (
        <span className="dropdown-text" title={attachEmpty.title}>
          {attachEmpty.text}
        </span>
      )}
      {left("artifact")}
      </div>
      {pick === "label" && <LabelPickWindow {...asWindow} viewOf={(typed) => view.palette(pick, draft, { typed })} measure={measureLabel} />}
      {pick === "blocked-by" && (
        <BlockersPickWindow {...asWindow} epic={view.epicOf(draft)} viewOf={(blockers) => view.palette(pick, draft, { blockers })} read={newBlockers} />
      )}
      {(pick === "epic" || pick === "assignee" || pick === "artifact") && <PickWindow {...asWindow} key={pick} view={view.palette(pick, draft)} agentAt={agentAt} />}
      <div className="tasks__compose-actions">
        {refusal !== null && <BoardLine tone="alarm" words={refusal} onDismiss={onDismissRefusal} />}
        <div className="tasks__composer-actions">
          <Button variant="secondary" onClick={onDiscard}>
            {NEW_TASK_WORDS.discard}
          </Button>
          <Button variant="primary" onClick={onCreate} disabled={!now.canCreate}>
            {NEW_TASK_WORDS.create}
          </Button>
        </div>
      </div>
    </aside>
  );
}
