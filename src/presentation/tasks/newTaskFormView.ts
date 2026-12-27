import type { Measure } from "../../ipc/generated/tasks/Measure";
import type { TaskPriority } from "../../ipc/generated/tasks/TaskPriority";
import type { TaskStatus } from "../../ipc/generated/tasks/TaskStatus";
import { headsOf, taskByKey, type HeldBoard } from "./boardView";
import { assigneeOf, draftAfterPick, draftOn, pickedOrNone, type TaskDraft } from "./formDraft";
import type { PaletteView } from "./palette";
import { NEW_TASK_NAME, NO_LABEL_TYPED, artifactPick, assigneePick, blockerPick, labelPick, parentPick, type FormPick, type TypedLabel } from "./picks";
import { NO_TEAM, teamFacts, type ShownTeam } from "./teamOnScreen";
import { PERSON, refusalWords } from "./refusalWords";
import { attachEmptyOf, type ArtifactsRegistry } from "./taskDetailView";
import { BOARD_TELLS_NO_ONE, STATUS_LABEL, assigneeWords, measuredCount, parentWords, pickedWords, priorityOptions, type ChoiceView } from "./words";

/** What an open window has of the board's answers: about the label typed,
 * and what the new task could wait on — null until it said. */
export interface FormRead {
  typed?: TypedLabel;
  blockers?: readonly string[] | null;
}

export interface NewTaskFormView {
  /** Names the team the task goes to. */
  title: string;
  /** The draft kept, as the board takes it now (`draftOn`): what the form
   * shows and Create sends, and under each field what is left out of it. */
  read(kept: TaskDraft): { draft: TaskDraft; leftOut: Partial<Record<FormPick, string>> };
  /** What the fields that open a window say for a draft. */
  picked(draft: TaskDraft): Record<FormPick, string>;
  /** The window a field opens, on what the draft holds: the card's own
   * pick, for a task not made yet. */
  palette(kind: FormPick, draft: TaskDraft, read?: FormRead): PaletteView;
  /** The draft once a row of that window was pressed. */
  pick(draft: TaskDraft, kind: FormPick, value: string, chosen: boolean): TaskDraft;
  /** The task the draft goes under, by key: what it may wait on depends on
   * it. */
  parentOf(draft: TaskDraft): string | null;
  /** Said where no artifact can be attached, and why; null while the field
   * opens its window. */
  attachEmpty(draft: TaskDraft): { text: string; title: string } | null;
  priorityOptions: (ChoiceView & { value: TaskPriority })[];
  /** Where it starts: To do, or the backlog. */
  statusOptions: (ChoiceView & { value: TaskStatus })[];
  /** Under the assignee: the addresses teammates use, or that nobody is
   * here yet. */
  addressHint: string;
  picksAssignee: boolean;
  bodyPlaceholder: string;
  /** Whether there is another answer than the draft's: a task new work of the
   * team may go under (the family rule's own answer for a task made now), or
   * none, for a draft that holds one. Else the field is plain words. */
  picksParent(draft: Pick<TaskDraft, "parent">): boolean;
}

/** The form's own words; the fields' names are FIELD_WORDS. */
export const NEW_TASK_WORDS = {
  panel: "New task",
  title: (team: string) => `New task · ${team}`,
  intro: (assigned: boolean) => assigned ? `Put work on the project board. ${BOARD_TELLS_NO_ONE}.` : "Add work to the project without a team.",
  close: "Close",
  closeTip: "Close — what is typed is kept for + Task (Esc)",
  discard: "Discard",
  create: "Create task",
  noNewWork: (parent: string) => `${parent} takes no new work any more`,
  otherTeam: (role: string) => `${role} was selected for a different team`,
  notOnTeam: (role: string) => `${role} is not on this team`,
  closed: (task: string) => `${task} is closed`,
  elsewhere: (task: string) => `${task} is no longer on the board`,
  noArtifact: (slug: string) => `${slug} is gone from the workspace`,
} as const;

/** What the form shows for its draft now. */
export interface FormNow {
  titleCount: ReturnType<typeof measuredCount>;
  /** What the board would refuse the title for — why Create waits — or
   * null. */
  titleProblem: { text: string; className: string } | null;
  bodyCount: ReturnType<typeof measuredCount>;
  canCreate: boolean;
  /** The task is on its way to the board. */
  busy: boolean;
}

/** What the form shows for its draft, as the board measured it (null: not
 * yet). An empty title nobody has touched is told quietly what it needs: a
 * form just opened does not start with a complaint. */
export function formNow(form: {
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
            text: refusalWords(problem, PERSON),
            className: !form.titleTouched && problem.kind === "blank" ? "tasks__field-problem tasks__field-problem--quiet" : "tasks__field-problem",
          },
    bodyCount: measuredCount(body),
    canCreate: fits && !sending,
    busy: sending,
  };
}

/** The tasks waited on, as their field shows them: one by its number and
 * title, several by their numbers. */
function blockersWords(board: HeldBoard, keys: readonly string[]): string {
  const only = keys.length === 1 ? taskByKey(board, keys[0]) : undefined;
  return only ? parentWords(only.head) : pickedWords(keys);
}

/** The new-task form over the board as its machine publishes it: the
 * priorities, start statuses and caps it publishes, and the tasks
 * of the team it says new work may go under; its artifacts are the
 * workspace's `registry`. */
export function newTaskFormViewOf(
  roster: readonly string[],
  board: HeldBoard,
  team: { id: string; name: string },
  registry: ArtifactsRegistry,
  teams: readonly ShownTeam[] = [],
): NewTaskFormView {
  const { facts } = board;
  const parents = Object.values(board.tasks).filter(({ facts }) => facts.admitsWork);
  const artifacts = registry.kind === "read" ? registry.artifacts : null;
  const parentPicked = (draft: Pick<TaskDraft, "parent">) => {
    const key = pickedOrNone(draft.parent);
    return key === null ? null : (taskByKey(board, key) ?? null);
  };
  const onBoard = (key: string) => taskByKey(board, key) ?? null;
  return {
    title: NEW_TASK_WORDS.title(team.name),
    read: (kept) => {
      const otherTeam = kept.assigneeTeam !== undefined && kept.assigneeTeam !== team.id;
      const { shown, gone } = draftOn(kept, {
        takesWork: (key) => parents.some((parent) => parent.head.id === key),
        onTeam: (role) => !otherTeam && roster.includes(role),
        waitsOn: (key) => {
          const task = onBoard(key);
          return task !== null && facts.open.includes(task.head.status);
        },
        hasArtifact: (slug) => artifacts === null || artifacts.some((one) => one.id === slug),
      });
      const words = {
        parent: gone.parent === null ? [] : [onBoard(gone.parent) === null ? NEW_TASK_WORDS.elsewhere(gone.parent) : NEW_TASK_WORDS.noNewWork(gone.parent)],
        assignee: gone.assignee === null ? [] : [otherTeam ? NEW_TASK_WORDS.otherTeam(gone.assignee) : NEW_TASK_WORDS.notOnTeam(gone.assignee)],
        "blocked-by": gone.blockedBy.map((key) => (onBoard(key) === null ? NEW_TASK_WORDS.elsewhere(key) : NEW_TASK_WORDS.closed(key))),
        artifact: gone.artifacts.map(NEW_TASK_WORDS.noArtifact),
      };
      return { draft: shown, leftOut: Object.fromEntries(Object.entries(words).flatMap(([field, said]) => (said.length === 0 ? [] : [[field, said.join("; ")]]))) };
    },
    picked: (draft) => ({
      parent: parentWords(parentPicked(draft)?.head ?? null),
      assignee: assigneeWords(assigneeOf(draft.assignee)),
      label: pickedWords(draft.labels),
      "blocked-by": blockersWords(board, draft.blockedBy),
      artifact: pickedWords(draft.artifacts.map((slug) => artifacts?.find((one) => one.id === slug)?.title ?? slug)),
    }),
    pick: (draft, kind, value, chosen) => draftAfterPick(draft, kind, value, chosen, facts.caps.labels, team.id, kind === "parent" ? taskByKey(board, value)?.head.assignmentV : undefined),
    parentOf: (draft) => pickedOrNone(draft.parent),
    attachEmpty: (draft) => (draft.artifacts.length > 0 ? null : attachEmptyOf(registry, draft.artifacts)),
    palette: (kind, draft, read = {}) => {
      switch (kind) {
        case "parent":
          return parentPick(NEW_TASK_NAME, parentPicked(draft), parents, board, teams);
        case "assignee":
          return assigneePick(NEW_TASK_NAME, assigneeOf(draft.assignee), roster, board, team);
        case "label": {
          const labels = labelPick(NEW_TASK_NAME, draft.labels, teamFacts(board, team.id)?.labels ?? [], facts.caps.labels, read.typed ?? NO_LABEL_TYPED);
          // A new one goes into the draft as the board would keep it, or two
          // spellings of one label would stand there side by side.
          return labels.made ? { ...labels, made: { ...labels.made, row: { ...labels.made.row, value: labels.made.as } } } : labels;
        }
        case "blocked-by": {
          const under = pickedOrNone(draft.parent);
          const offered = read.blockers ?? null;
          return blockerPick(
            NEW_TASK_NAME,
            kind,
            { chosen: headsOf(board, draft.blockedBy), offered: offered === null ? null : headsOf(board, offered) },
            (id) => under !== null && taskByKey(board, id)?.facts.epic === under,
            facts.person,
            teams,
          );
        }
        case "artifact":
          return artifactPick(NEW_TASK_NAME, draft.artifacts, artifacts);
      }
    },
    picksParent: (draft) => parents.length > 0 || pickedOrNone(draft.parent) !== null,
    priorityOptions: priorityOptions(facts.priorities),
    statusOptions: facts.createStatuses.map((status) => ({ value: status, label: STATUS_LABEL[status] })),
    picksAssignee: team.id !== NO_TEAM.id,
    addressHint: team.id === NO_TEAM.id
      ? "Choose a team before assigning an agent."
      : roster.length > 0
        ? `The addresses teammates use: ${roster.join(" · ")}. Assigning tells no one either.`
        : "No agents on this team yet — the task waits unassigned.",
    bodyPlaceholder: `What to do — markdown. Up to ${facts.caps.body.toLocaleString("en-US")} characters`,
  };
}
