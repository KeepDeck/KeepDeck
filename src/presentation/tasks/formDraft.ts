/**
 * What the new-task form holds and what it hands the board — mapped here,
 * with the defaults the board publishes, so no component re-spells
 * "normal" or turns an empty pick into the pool on its own.
 */
import type { NewTask } from "../../ipc/generated/tasks/NewTask";
import type { TaskPriority } from "../../ipc/generated/tasks/TaskPriority";
import type { TaskStatus } from "../../ipc/generated/tasks/TaskStatus";
import type { FormPick } from "./picks";

export interface TaskDraft {
  title: string;
  body: string;
  /** A role address, or "" for the pool. */
  assignee: string;
  /** Keep a saved role tied to its team across changes of the form. */
  assigneeTeam?: string;
  priority: TaskPriority;
  /** Where it starts: ready to take, or parked in the backlog — one of
   * the statuses the board makes tasks in. */
  status: TaskStatus;
  /** The task it goes under (a key), or "" for none. */
  parent: string;
  parentAssignmentV?: number;
  /** Its labels, as the board keeps them. */
  labels: readonly string[];
  /** The tasks it waits on, by key. */
  blockedBy: readonly string[];
  /** The artifacts attached, by slug. */
  artifacts: readonly string[];
}

/** An empty draft, at the priority a new task takes unless told. */
export function emptyDraft(defaultPriority: TaskPriority): TaskDraft {
  return { title: "", body: "", assignee: "", priority: defaultPriority, status: "todo", parent: "", labels: [], blockedBy: [], artifacts: [] };
}

/** Whether `draft` says more than the `empty` one: anything but the
 * parent, which the form was opened in and nobody typed. */
function holdsWork(draft: TaskDraft, empty: TaskDraft): boolean {
  const { labels, blockedBy, artifacts } = draft;
  if (labels.length + blockedBy.length + artifacts.length > 0) return true;
  const plain = ["title", "body", "assignee", "priority", "status"] as const;
  return plain.some((field) => draft[field] !== empty[field]);
}

/** The title of the new task being written, or null: a draft with none yet
 * can be given one. */
export function titleWriting(kept: TaskDraft | null): string | null {
  const title = kept?.title.trim() ?? "";
  return title === "" ? null : title;
}

/** The draft the form opens on: the one `kept`, begun as the person said:
 * under `parent` when one is named, with `title` when one is typed. Null for
 * an empty one: a parent the form was once opened under, and left with nothing
 * typed, does not wait for the next task. */
export function draftOpened(kept: TaskDraft | null, { parent, title }: { parent: string | null; title: string }, empty: TaskDraft, parentAssignmentV?: number): TaskDraft | null {
  const held = kept !== null && holdsWork(kept, empty) ? kept : null;
  if (parent === null && title === "") return held;
  const draft = held ?? empty;
  return { ...draft, ...(parent === null ? {} : { parent, parentAssignmentV }), title: title === "" ? draft.title : title };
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
    assignee: now.assigneeTeam === sent.assigneeTeam ? left("assignee") : now.assignee,
    assigneeTeam: now.assigneeTeam,
    priority: left("priority"),
    status: left("status"),
    parent: left("parent"),
    parentAssignmentV: now.parentAssignmentV,
    labels: left("labels"),
    blockedBy: left("blockedBy"),
    artifacts: left("artifacts"),
  };
  return holdsWork(rest, empty) ? rest : null;
}

/** What the board takes of a draft now, as its form asks. */
export interface DraftBoard {
  /** Whether new work may go under the task. */
  takesWork(parent: string): boolean;
  /** Whether the role is on the team. */
  onTeam(role: string): boolean;
  /** Whether the new task can still wait on this project task. */
  waitsOn(task: string): boolean;
  /** Whether the workspace has the artifact; true too while its artifacts
   * are not read. */
  hasArtifact(slug: string): boolean;
}

/** What a draft holds that the board does not take. */
export interface DraftGone {
  parent: string | null;
  assignee: string | null;
  blockedBy: readonly string[];
  artifacts: readonly string[];
}

/** A draft read against the board as it stands: what the form shows and
 * Create sends, and what is left out of it. Read each time and never written
 * back, so what the board takes again is there again. */
export function draftOn(draft: TaskDraft, board: DraftBoard): { shown: TaskDraft; gone: DraftGone } {
  const gone: DraftGone = {
    parent: draft.parent === "" || board.takesWork(draft.parent) ? null : draft.parent,
    assignee: draft.assignee === "" || board.onTeam(draft.assignee) ? null : draft.assignee,
    blockedBy: draft.blockedBy.filter((task) => !board.waitsOn(task)),
    artifacts: draft.artifacts.filter((slug) => !board.hasArtifact(slug)),
  };
  const shown: TaskDraft = {
    ...draft,
    parent: gone.parent === null ? draft.parent : "",
    assignee: gone.assignee === null ? draft.assignee : "",
    blockedBy: draft.blockedBy.filter((task) => !gone.blockedBy.includes(task)),
    artifacts: draft.artifacts.filter((slug) => !gone.artifacts.includes(slug)),
  };
  return { shown, gone };
}

/** What a picker's value means: its empty pick is none — no assignee
 * (the pool), no parent. The one reading, for every picker that offers none. */
export function pickedOrNone(value: string): string | null {
  return value === "" ? null : value;
}

/** `list` with `value` taken off, when it was `chosen`, else put on once. */
function toggled(list: readonly string[], value: string, chosen: boolean): readonly string[] {
  if (chosen) return list.filter((other) => other !== value);
  return list.includes(value) ? list : [...list, value];
}

/** The draft once `value` was pressed in the window of `pick`, `chosen` as
 * it stood there. The board hears of it only at Create, so it is here that
 * one label more than `maxLabels` is not taken. */
export function draftAfterPick(draft: TaskDraft, pick: FormPick, value: string, chosen: boolean, maxLabels: number, teamId?: string, parentAssignmentV?: number): TaskDraft {
  switch (pick) {
    case "parent":
      return { ...draft, parent: value, parentAssignmentV };
    case "assignee":
      return { ...draft, assignee: value, assigneeTeam: teamId };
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

/** The new task the draft asks the board for. */
export function newTaskOf(draft: TaskDraft, teamId?: string | null): NewTask {
  const parent = pickedOrNone(draft.parent);
  return {
    title: draft.title,
    body: draft.body,
    ...(teamId === null ? { assignment: "none" as const } : { teamId, assignee: assigneeOf(draft.assignee) }),
    priority: draft.priority,
    status: draft.status,
    ...(parent === null ? {} : { parent, parentAssignmentV: draft.parentAssignmentV }),
    ...(draft.labels.length === 0 ? {} : { labels: [...draft.labels] }),
    ...(draft.blockedBy.length === 0 ? {} : { blockedBy: [...draft.blockedBy] }),
    ...(draft.artifacts.length === 0 ? {} : { artifacts: [...draft.artifacts] }),
  };
}
