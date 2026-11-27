import {
  CREATE_STATUSES,
  DEFAULT_PRIORITY,
  TASK_CAPS,
  TASK_KINDS,
  TASK_PRIORITIES,
  canHaveEpic,
  epicCandidates,
  type TaskBoard,
  type TaskKind,
  type TaskPriority,
} from "../../domain/tasks";
import type { TaskHead } from "../../ipc/generated/tasks/TaskHead";
import type { TaskStatus } from "../../ipc/generated/tasks/TaskStatus";
import { taskByKey, type HeldBoard } from "./boardView";
import { draftUnder, type TaskDraft } from "./formDraft";
import { KIND_LABEL, NO_EPIC_CHOICE, POOL_CHOICE, STATUS_LABEL, epicChoice, priorityOptions, type ChoiceView } from "./words";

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
  intro: "Put work on the team's board — assign it now or leave it unassigned for whoever takes it.",
  cancel: "Cancel",
  create: "Create task",
} as const;


export function newTaskFormView(
  roster: readonly string[],
  /** The board and team the form makes the task on — where its epics are. */
  board: TaskBoard | null,
  teamId: string | null,
  /** The epic the form was opened in, or null. */
  epic: string | null,
): NewTaskFormView {
  // The rule's own list, asked for work about to be made in todo.
  const kind = TASK_KINDS.find(canHaveEpic);
  if (kind === undefined) throw new Error("no task kind may stand under an epic");
  const epics = board === null || teamId === null ? [] : epicCandidates({ kind, teamId, status: "todo" }, board);
  return formView({
    roster,
    kinds: TASK_KINDS,
    underEpic: TASK_KINDS.filter(canHaveEpic),
    epics,
    epic,
    priorities: TASK_PRIORITIES,
    defaultPriority: DEFAULT_PRIORITY,
    createStatuses: CREATE_STATUSES,
    bodyCap: TASK_CAPS.bodyMax,
  });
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
  return formView({
    roster,
    kinds: facts.kinds,
    underEpic: facts.underEpic,
    epics,
    epic,
    priorities: facts.priorities,
    defaultPriority: facts.defaultPriority,
    createStatuses: facts.createStatuses,
    bodyCap: facts.caps.body,
  });
}

/** The form from what it offers, whichever board it was read from. */
function formView(input: {
  roster: readonly string[];
  kinds: readonly TaskKind[];
  underEpic: readonly TaskKind[];
  epics: readonly Pick<TaskHead, "id" | "title">[];
  /** The epic the form was opened in, or null. */
  epic: string | null;
  priorities: readonly TaskPriority[];
  defaultPriority: TaskPriority;
  createStatuses: readonly TaskStatus[];
  /** The longest a brief may be kept, in characters. */
  bodyCap: number;
}): NewTaskFormView {
  const { roster, epics, epic } = input;
  return {
    kindOptions: input.kinds.map((kind) => ({ value: kind, label: KIND_LABEL[kind] })),
    epicOptions: [NO_EPIC_CHOICE, ...epics.map(epicChoice)],
    underEpic: input.underEpic,
    // Opened in an epic new work cannot go under (closed meanwhile): the
    // form starts under none rather than on a pick it would refuse.
    draft: draftUnder(epic !== null && epics.some((candidate) => candidate.id === epic) ? epic : null, input.defaultPriority),
    assigneeOptions: [
      POOL_CHOICE,
      ...roster.map((role) => ({ value: role, label: role })),
    ],
    priorityOptions: priorityOptions(input.priorities),
    statusOptions: input.createStatuses.map((status) => ({ value: status, label: STATUS_LABEL[status] })),
    addressHint:
      roster.length > 0
        ? `The address teammates use — ${roster.join(" · ")} — or leave it unassigned, for whoever takes it.`
        : "No agents on this team yet — the task waits unassigned.",
    bodyPlaceholder: `What to do — markdown, up to ${Math.round(input.bodyCap / 1024)} KiB; a long brief belongs in an artifact`,
  };
}
