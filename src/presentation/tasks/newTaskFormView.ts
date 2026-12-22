import type { Measure } from "../../ipc/generated/tasks/Measure";
import type { TaskKind } from "../../ipc/generated/tasks/TaskKind";
import type { TaskPriority } from "../../ipc/generated/tasks/TaskPriority";
import type { TaskStatus } from "../../ipc/generated/tasks/TaskStatus";
import { sentence } from "../sentence";
import { taskByKey, viewsOf, type HeldBoard } from "./boardView";
import { assigneeOf, draftUnder, pickedOrNone, takesAnEpicOn, type TaskDraft } from "./formDraft";
import type { PaletteView } from "./palette";
import { assigneePick, epicPick, NEW_TASK_NAME, type FormPick } from "./picks";
import { taskRefusalWords } from "./refusalWords";
import { BOARD_TELLS_NO_ONE, KIND_LABEL, STATUS_LABEL, assigneeWords, epicWords, measuredCount, priorityOptions, type ChoiceView } from "./words";

export interface NewTaskFormView {
  /** What the fields that open a window say for a draft. */
  picked(draft: Pick<TaskDraft, "assignee" | "parent">): Record<FormPick, string>;
  /** The window a field opens, on what the draft holds: the card's own
   * pick, for a task not made yet. */
  palette(kind: FormPick, draft: Pick<TaskDraft, "assignee" | "parent">): PaletteView;
  priorityOptions: (ChoiceView & { value: TaskPriority })[];
  /** Where it starts: To do, or the backlog. */
  statusOptions: (ChoiceView & { value: TaskStatus })[];
  /** Under the assignee: the addresses teammates use, or that nobody is
   * here yet. */
  addressHint: string;
  bodyPlaceholder: string;
  /** Work or an epic. */
  kindOptions: (ChoiceView & { value: TaskKind })[];
  /** Whether there is another answer than the draft's: an epic new work of
   * the team may go under (the family rule's own answer for a task made
   * now), or none, for a draft that holds an epic — one closed since it was
   * picked too. Else the field is plain words. */
  picksEpic(draft: Pick<TaskDraft, "parent">): boolean;
  /** The kinds that go under an epic: the epic picker shows for those. */
  underEpic: readonly TaskKind[];
  /** What the form holds as it opens. */
  draft: TaskDraft;
}

/** The form's own words; the fields' names are FIELD_WORDS. */
export const NEW_TASK_WORDS = {
  panel: "New task",
  intro: `Put work on the team's board. ${BOARD_TELLS_NO_ONE}.`,
  cancel: "Cancel",
  create: "Create task",
} as const;

/** What the form shows for its draft now. */
export interface FormNow {
  titleCount: ReturnType<typeof measuredCount>;
  /** What the board would refuse the title for — why Create waits — or
   * null. */
  titleProblem: { text: string; className: string } | null;
  bodyCount: ReturnType<typeof measuredCount>;
  /** Whether the epic's picker is there: the kind picked goes under one. */
  epicShown: boolean;
  canCreate: boolean;
  /** The task is on its way to the board. */
  busy: boolean;
}

/** What the form shows for its draft, as the board measured it (null: not
 * yet). An empty title nobody has touched is told quietly what it needs: a
 * form just opened does not start with a complaint. */
export function formNow(form: {
  draft: Pick<TaskDraft, "kind">;
  underEpic: readonly TaskKind[];
  title: Measure | null;
  body: Measure | null;
  titleTouched: boolean;
  sending: boolean;
}): FormNow {
  const { title, body, sending } = form;
  const problem = title?.problem ?? null;
  const fits = title !== null && problem === null && body !== null && body.problem === null;
  return {
    titleCount: measuredCount(title),
    titleProblem:
      problem === null
        ? null
        : {
            text: sentence(taskRefusalWords(problem)),
            className: !form.titleTouched && problem.kind === "blank" ? "tasks__field-problem tasks__field-problem--quiet" : "tasks__field-problem",
          },
    bodyCount: measuredCount(body),
    epicShown: takesAnEpicOn(form.draft, form.underEpic),
    canCreate: fits && !sending,
    busy: sending,
  };
}

/** The new-task form over the board as its machine publishes it: the
 * kinds, priorities, start statuses and caps it publishes, and the epics
 * it says new work of the team may go under. */
export function newTaskFormViewOf(roster: readonly string[], board: HeldBoard, team: { id: string; name: string }, epic: string | null): NewTaskFormView {
  const { facts } = board;
  const epics = viewsOf(board, board.teams[team.id]?.newTaskEpics ?? []);
  const epicOf = (draft: Pick<TaskDraft, "parent">) => {
    const key = pickedOrNone(draft.parent);
    return key === null ? null : (taskByKey(board, key) ?? null);
  };
  return {
    kindOptions: facts.kinds.map((kind) => ({ value: kind, label: KIND_LABEL[kind] })),
    picked: (draft) => ({ epic: epicWords(epicOf(draft)?.head ?? null), assignee: assigneeWords(assigneeOf(draft.assignee)) }),
    palette: (kind, draft) => {
      switch (kind) {
        case "epic":
          return epicPick(NEW_TASK_NAME, epicOf(draft), epics, board, team.id);
        case "assignee":
          return assigneePick(NEW_TASK_NAME, assigneeOf(draft.assignee), roster, board, team);
      }
    },
    picksEpic: (draft) => epics.length > 0 || pickedOrNone(draft.parent) !== null,
    underEpic: facts.underEpic,
    // Opened in an epic new work cannot go under (closed meanwhile): the
    // form starts under none rather than on a pick it would refuse.
    draft: draftUnder(epic !== null && epics.some((candidate) => candidate.head.id === epic) ? epic : null, facts.defaultPriority),
    priorityOptions: priorityOptions(facts.priorities),
    statusOptions: facts.createStatuses.map((status) => ({ value: status, label: STATUS_LABEL[status] })),
    addressHint:
      roster.length > 0
        ? `The addresses teammates use: ${roster.join(" · ")}. Assigning tells no one either.`
        : "No agents on this team yet — the task waits unassigned.",
    bodyPlaceholder: `What to do — markdown. Up to ${facts.caps.body.toLocaleString("en-US")} characters`,
  };
}
