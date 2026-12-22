import type { Measure } from "../../ipc/generated/tasks/Measure";
import type { TaskKind } from "../../ipc/generated/tasks/TaskKind";
import type { TaskPriority } from "../../ipc/generated/tasks/TaskPriority";
import type { TaskStatus } from "../../ipc/generated/tasks/TaskStatus";
import { taskByKey, type HeldBoard } from "./boardView";
import { draftUnder, takesAnEpicOn, type TaskDraft } from "./formDraft";
import { taskRefusalWords } from "./refusalWords";
import { BOARD_TELLS_NO_ONE, KIND_LABEL, NO_EPIC_CHOICE, POOL_CHOICE, STATUS_LABEL, epicChoice, measuredCount, priorityOptions, type ChoiceView } from "./words";

export interface NewTaskFormView {
  assigneeOptions: ChoiceView[];
  priorityOptions: (ChoiceView & { value: TaskPriority })[];
  /** Where it starts: To do, or the backlog. */
  statusOptions: (ChoiceView & { value: TaskStatus })[];
  /** Under the assignee: the addresses teammates use, or that nobody is
   * here yet. */
  addressHint: string;
  bodyPlaceholder: string;
  /** Work or an epic. */
  kindOptions: (ChoiceView & { value: TaskKind })[];
  /** None, then the team's epics new work may go under (the family rule's
   * own answer for a task made now). */
  epicOptions: ChoiceView[];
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

/** A refusal's words as a line of their own. */
function sentence(words: string): string {
  return words.charAt(0).toUpperCase() + words.slice(1);
}

/** The new-task form over the board as its machine publishes it: the
 * kinds, priorities, start statuses and caps it publishes, and the epics
 * it says new work of the team may go under. */
export function newTaskFormViewOf(roster: readonly string[], board: HeldBoard, teamId: string, epic: string | null): NewTaskFormView {
  const { facts } = board;
  const epics = (board.teams[teamId]?.newTaskEpics ?? []).flatMap((key) => {
    const found = taskByKey(board, key);
    return found ? [found.head] : [];
  });
  return {
    kindOptions: facts.kinds.map((kind) => ({ value: kind, label: KIND_LABEL[kind] })),
    epicOptions: [NO_EPIC_CHOICE, ...epics.map(epicChoice)],
    underEpic: facts.underEpic,
    // Opened in an epic new work cannot go under (closed meanwhile): the
    // form starts under none rather than on a pick it would refuse.
    draft: draftUnder(epic !== null && epics.some((candidate) => candidate.id === epic) ? epic : null, facts.defaultPriority),
    assigneeOptions: [
      POOL_CHOICE,
      ...roster.map((role) => ({ value: role, label: role })),
    ],
    priorityOptions: priorityOptions(facts.priorities),
    statusOptions: facts.createStatuses.map((status) => ({ value: status, label: STATUS_LABEL[status] })),
    addressHint:
      roster.length > 0
        ? `The addresses teammates use: ${roster.join(" · ")}. Assigning tells no one either.`
        : "No agents on this team yet — the task waits unassigned.",
    bodyPlaceholder: `What to do — markdown. Up to ${facts.caps.body.toLocaleString("en-US")} characters`,
  };
}
