/**
 * What the new-task form holds and what it hands the board — mapped here,
 * with the defaults the board publishes, so no component re-spells
 * "normal" or turns an empty pick into the pool on its own.
 */
import type { NewTask } from "../../ipc/generated/tasks/NewTask";
import type { TaskKind } from "../../ipc/generated/tasks/TaskKind";
import type { TaskPriority } from "../../ipc/generated/tasks/TaskPriority";
import type { TaskStatus } from "../../ipc/generated/tasks/TaskStatus";
import type { FormPick } from "./picks";

export interface TaskDraft {
  title: string;
  body: string;
  /** A role address, or "" for the pool. */
  assignee: string;
  priority: TaskPriority;
  /** Where it starts: ready to take, or parked in the backlog — one of
   * the statuses the board makes tasks in. */
  status: TaskStatus;
  /** Work, or an epic. */
  kind: TaskKind;
  /** The epic it goes under (a key), or "" for none — work only. */
  parent: string;
  /** Its labels, as the board keeps them. */
  labels: readonly string[];
  /** The tasks it waits on, by key. */
  blockedBy: readonly string[];
  /** The artifacts attached, by slug. */
  artifacts: readonly string[];
}

/** An empty draft, at the priority a new task takes unless told. */
export function emptyDraft(defaultPriority: TaskPriority): TaskDraft {
  return { title: "", body: "", assignee: "", priority: defaultPriority, status: "todo", kind: "task", parent: "", labels: [], blockedBy: [], artifacts: [] };
}

/** Whether `draft` says more than the `empty` one: anything but the epic,
 * which the form was opened in and nobody typed. */
function holdsWork(draft: TaskDraft, empty: TaskDraft): boolean {
  const { labels, blockedBy, artifacts } = draft;
  if (labels.length + blockedBy.length + artifacts.length > 0) return true;
  const plain = ["title", "body", "assignee", "priority", "status", "kind"] as const;
  return plain.some((field) => draft[field] !== empty[field]);
}

/** `kept`, or an empty one, begun as work or an epic with `title`; "" leaves
 * the title it has. What waits for no next task (`draftOpened`) is not begun
 * on. */
export function draftBegun(kept: TaskDraft | null, begun: { as: TaskKind; title: string }, empty: TaskDraft): TaskDraft {
  const draft = draftOpened(kept, null, empty) ?? empty;
  return { ...draft, kind: begun.as, title: begun.title === "" ? draft.title : begun.title };
}

/** The title of the new task being written, or null: a draft with none yet
 * can be given one. */
export function titleWriting(kept: TaskDraft | null): string | null {
  const title = kept?.title.trim() ?? "";
  return title === "" ? null : title;
}

/** The draft the form opens on: the one `kept`, in `epic` when it is opened
 * in one — then it is work, for an epic goes under none. Null for an empty
 * one: an epic the form was once opened in, and left with nothing typed, does
 * not wait for the next task. */
export function draftOpened(kept: TaskDraft | null, epic: string | null, empty: TaskDraft): TaskDraft | null {
  if (epic !== null) return { ...(kept ?? empty), kind: "task", parent: epic };
  return kept !== null && holdsWork(kept, empty) ? kept : null;
}

/** What is left of the draft `now` once the task `sent` from it was made:
 * each field as it was sent is empty again, and what was typed since stays.
 * Null when that is nothing. */
export function draftAfterCreate(now: TaskDraft | null, sent: TaskDraft, empty: TaskDraft): TaskDraft | null {
  if (now === null) return null;
  const left = <K extends keyof TaskDraft>(field: K): TaskDraft[K] => (now[field] === sent[field] ? empty[field] : now[field]);
  const rest: TaskDraft = {
    title: left("title"),
    body: left("body"),
    assignee: left("assignee"),
    priority: left("priority"),
    status: left("status"),
    kind: left("kind"),
    parent: left("parent"),
    labels: left("labels"),
    blockedBy: left("blockedBy"),
    artifacts: left("artifacts"),
  };
  return holdsWork(rest, empty) ? rest : null;
}

/** What the board takes of a draft now, as its form asks. */
export interface DraftBoard {
  /** Whether new work may go under the epic. */
  takesWork(epic: string): boolean;
  /** Whether the role is on the team. */
  onTeam(role: string): boolean;
  /** Whether the team's new task could wait on it: open, and the team's. */
  waitsOn(task: string): boolean;
  /** Whether the workspace has the artifact; true too while its artifacts
   * are not read. */
  hasArtifact(slug: string): boolean;
}

/** What a draft holds that the board does not take. */
export interface DraftGone {
  epic: string | null;
  assignee: string | null;
  blockedBy: readonly string[];
  artifacts: readonly string[];
}

/** A draft read against the board as it stands: what the form shows and
 * Create sends, and what is left out of it. Read each time and never written
 * back, so what the board takes again is there again. */
export function draftOn(draft: TaskDraft, board: DraftBoard): { shown: TaskDraft; gone: DraftGone } {
  const gone: DraftGone = {
    epic: draft.parent === "" || board.takesWork(draft.parent) ? null : draft.parent,
    assignee: draft.assignee === "" || board.onTeam(draft.assignee) ? null : draft.assignee,
    blockedBy: draft.blockedBy.filter((task) => !board.waitsOn(task)),
    artifacts: draft.artifacts.filter((slug) => !board.hasArtifact(slug)),
  };
  const shown: TaskDraft = {
    ...draft,
    parent: gone.epic === null ? draft.parent : "",
    assignee: gone.assignee === null ? draft.assignee : "",
    blockedBy: draft.blockedBy.filter((task) => !gone.blockedBy.includes(task)),
    artifacts: draft.artifacts.filter((slug) => !gone.artifacts.includes(slug)),
  };
  return { shown, gone };
}

/** Whether the draft asks for an epic, on a board whose kinds that go
 * under one are `underEpic`. */
export function takesAnEpicOn(draft: Pick<TaskDraft, "kind">, underEpic: readonly TaskKind[]): boolean {
  return underEpic.includes(draft.kind);
}

/** What a picker's value means: its empty pick is none — no assignee
 * (the pool), no epic. The one reading, for every picker that offers none. */
export function pickedOrNone(value: string): string | null {
  return value === "" ? null : value;
}

/** The epic the draft goes under, by key, or null. One picked before the
 * kind was turned to epic is not it: an epic goes under none. */
export function epicOn(draft: Pick<TaskDraft, "kind" | "parent">, underEpic: readonly TaskKind[]): string | null {
  return takesAnEpicOn(draft, underEpic) ? pickedOrNone(draft.parent) : null;
}

/** `list` with `value` taken off, when it was `chosen`, else put on once. */
function toggled(list: readonly string[], value: string, chosen: boolean): readonly string[] {
  if (chosen) return list.filter((other) => other !== value);
  return list.includes(value) ? list : [...list, value];
}

/** The draft once `value` was pressed in the window of `pick`, `chosen` as
 * it stood there. The board hears of it only at Create, so it is here that
 * one label more than `maxLabels` is not taken. */
export function draftAfterPick(draft: TaskDraft, pick: FormPick, value: string, chosen: boolean, maxLabels: number): TaskDraft {
  switch (pick) {
    case "epic":
      return { ...draft, parent: value };
    case "assignee":
      return { ...draft, assignee: value };
    case "label":
      return !chosen && draft.labels.length >= maxLabels ? draft : { ...draft, labels: toggled(draft.labels, value, chosen) };
    case "blocked-by":
      return { ...draft, blockedBy: toggled(draft.blockedBy, value, chosen) };
    case "artifact":
      return { ...draft, artifacts: toggled(draft.artifacts, value, chosen) };
  }
}

/** The assignee a picker's value means: an empty pick is the pool. */
export function assigneeOf(value: string): string | null {
  return pickedOrNone(value);
}

/** The new task the draft asks the board for, on a board whose kinds that
 * go under an epic are `underEpic`. */
export function newTaskOf(draft: TaskDraft, underEpic: readonly TaskKind[]): Omit<NewTask, "teamId"> {
  const parent = epicOn(draft, underEpic);
  return {
    title: draft.title,
    body: draft.body,
    assignee: assigneeOf(draft.assignee),
    priority: draft.priority,
    status: draft.status,
    kind: draft.kind,
    ...(parent === null ? {} : { parent }),
    ...(draft.labels.length === 0 ? {} : { labels: [...draft.labels] }),
    ...(draft.blockedBy.length === 0 ? {} : { blockedBy: [...draft.blockedBy] }),
    ...(draft.artifacts.length === 0 ? {} : { artifacts: [...draft.artifacts] }),
  };
}
