/**
 * The board's commands' answers to an agent, from what the boards'
 * machines answer: each in the shape and the key order agents read today,
 * which the committed transcripts pin. Every value is the board's; this
 * only lays it out — a row, a task, its past, what changed, the brief, a
 * search's hits, and a write's answer with its notes.
 */
import type { Brief } from "../../ipc/generated/tasks/Brief";
import type { CopySource } from "../../ipc/generated/tasks/CopySource";
import type { Full } from "../../ipc/generated/tasks/Full";
import type { Hit } from "../../ipc/generated/tasks/Hit";
import type { More } from "../../ipc/generated/tasks/More";
import type { NotCarried } from "../../ipc/generated/tasks/NotCarried";
import type { NotSaved } from "../../ipc/generated/tasks/NotSaved";
import type { Row } from "../../ipc/generated/tasks/Row";
import type { Since } from "../../ipc/generated/tasks/Since";
import type { Task } from "../../ipc/generated/tasks/Task";
import type { TaskField } from "../../ipc/generated/tasks/TaskField";
import type { TaskKind } from "../../ipc/generated/tasks/TaskKind";
import type { TaskPast } from "../../ipc/generated/tasks/TaskPast";
import { EPIC_NOTE, copiedNote, placedNote, unsavedNote } from "./agentWords";
import { notSavedWords } from "./boardWords";

type Answer = Record<string, unknown>;

/** A moment as an agent reads it: ISO 8601 in UTC, to the second. Rounded
 * down, so that a task.since from it holds the change it came from. */
export function timeAnswer(at: number): string {
  return `${new Date(Math.floor(at / 1000) * 1000).toISOString().slice(0, 19)}Z`;
}

/** An entry of a task's past, its moment as an agent reads one. */
const dated = <T extends { at: number }>(entry: T) => ({ ...entry, at: timeAnswer(entry.at) });

/** What a task's history holds, as a count is taken of it. */
interface Histories {
  comments: readonly { n: number }[];
  log: readonly unknown[];
  briefs: readonly unknown[];
}

/** A task a write's answer is about, as the board answered it. */
type Written = Pick<Task, "id" | "teamId" | "assignmentV" | "status" | "priority" | "assignee"> & Histories;

/** What a task leaves for another call, counted: its comments, its change
 * log and its earlier briefs. */
export function moreOf(task: Histories): More {
  return { comments: task.comments.length, history: task.log.length, briefVersions: task.briefs.length };
}

/** Role addresses are local to a team. Keep the team and its version next
 * to the role on every read and write, even after the task leaves a team. */
function assignmentOf({ teamId, assignmentV, assignee }: Pick<Written, "teamId" | "assignmentV" | "assignee">) {
  return { teamId, assignmentV, assignee };
}

/** A task as a list shows it: identity and standing, how its subtasks stand
 * and the task it is under where they are. */
export function rowAnswer(row: Row): Answer {
  return {
    id: row.id,
    title: row.title,
    ...(row.subtasks !== undefined ? { subtasks: row.subtasks } : {}),
    ...(row.parent !== undefined ? { parent: row.parent } : {}),
    status: row.status,
    priority: row.priority,
    ...assignmentOf(row),
    author: row.author,
    ...(row.authorTeamId === undefined ? {} : { authorTeamId: row.authorTeamId }),
    blockedBy: row.blockedBy,
    labels: row.labels,
    issuable: row.issuable,
    artifacts: row.artifacts,
    updated: timeAnswer(row.updated),
    more: row.more,
  };
}

/** Where a copy came from, as an agent reads it: the key, "gone" for a
 * source no longer on the board, null for a task that is no copy. */
function copiedFromAnswer(source: CopySource | null): string | null {
  if (source === null) return null;
  return source.kind === "gone" ? "gone" : source.id;
}

/** One task as it stands, its brief whole and its thread while it is open. */
export function fullAnswer(full: Full): Answer {
  return {
    id: full.id,
    title: full.title,
    body: full.body,
    bodyV: full.bodyV,
    status: full.status,
    priority: full.priority,
    ...assignmentOf(full),
    author: full.author,
    ...(full.authorTeamId === undefined ? {} : { authorTeamId: full.authorTeamId }),
    artifacts: full.artifacts,
    labels: full.labels,
    created: timeAnswer(full.created),
    updated: timeAnswer(full.updated),
    parent: full.parent,
    ...(full.subtasks !== undefined ? { subtasks: full.subtasks } : {}),
    ...(full.comments !== undefined ? { comments: full.comments.map(dated) } : {}),
    more: full.more,
    blockedBy: full.blockedBy,
    issuable: full.issuable,
    blockers: full.blockers,
    ...(full.waitingParent !== undefined ? { waitingParent: full.waitingParent } : {}),
    unblocks: full.unblocks,
    copiedFrom: copiedFromAnswer(full.copiedFrom),
    copies: full.copies,
  };
}

/** A task's past, one kind at a time. */
export function pastAnswer(past: TaskPast): Answer {
  switch (past.kind) {
    case "log":
      return { id: past.id, log: past.log.map(dated), more: past.more };
    case "comments":
      return { id: past.id, comments: past.comments.map(dated), more: past.more };
    case "briefs":
      return { id: past.id, current: past.current, briefs: past.briefs, more: past.more };
  }
}

/** The tasks touched since a mark, each as its row with what changed. */
export function sinceAnswer(tasks: readonly Since[], cursor?: string): Answer {
  return { count: tasks.length, tasks: tasks.map((task) => ({ ...rowAnswer(task), changed: task.changed })), ...(cursor === undefined ? {} : { cursor }) };
}

/** The board at a glance, for whoever runs it. */
export function briefAnswer(brief: Brief): Answer {
  return { board: brief.board, waitingOnYou: brief.waitingOnYou.map(rowAnswer), labels: brief.labels.map(({ label, count }) => ({ label, tasks: count })) };
}

/** What a list asked for by a kind says of it, by how many it found. */
const kindNote = (kind: TaskKind | null, found: number): Answer => {
  const note = EPIC_NOTE.listed(kind, found);
  return note === null ? {} : { note };
};

/** A search's hits, best first, each with where it matched; asked for by
 * `kind`, or by none. */
export function hitsAnswer(hits: readonly Hit[], kind: TaskKind | null): Answer {
  return {
    count: hits.length,
    ...kindNote(kind, hits.length),
    hits: hits.map((hit) => ({
      ...rowAnswer(hit),
      matched: hit.matched.kind === "brief" ? "brief" : `comment ${hit.matched.n}`,
      snippet: hit.snippet,
    })),
  };
}

/** A list's rows, asked for by `kind`, or by none. */
export function listAnswer(rows: readonly Row[], kind: TaskKind | null, cursor?: string): Answer {
  return { count: rows.length, ...kindNote(kind, rows.length), tasks: rows.map(rowAnswer), ...(cursor === undefined ? {} : { cursor }) };
}

/** Every answer's tail: the counts of what the task it is about left for
 * another call, when it is about one, and the board's rev for the next
 * task.since. */
export function answered(body: Answer, rev: number | null, about?: Histories): Answer {
  return { ...body, ...(about === undefined ? {} : { more: moreOf(about) }), rev };
}

/** What a write's answer says of being saved: whether it is, and the note
 * when it is not. */
export interface Saved {
  saved: boolean;
  /** Its words when not saved yet, or "" when saved. */
  unsaved: string;
}

/** A write's being saved, as the board answered it. */
export function savedOf(unsaved: NotSaved | null, retrying: boolean): Saved {
  return { saved: unsaved === null, unsaved: unsavedNote(unsaved === null, unsaved === null ? null : notSavedWords(unsaved), retrying) };
}

/** A task made: where it stands, under the parent the call asked for, and
 * what became of the kind it asked for; `asked.by` is the asker's address. */
export function createdAnswer(task: Written, asked: { by: string; parent: string | null; kind: TaskKind | undefined }, saved: Saved, rev: number | null): Answer {
  return answered(
    {
      id: task.id,
      ...(asked.parent !== null ? { parent: asked.parent } : {}),
      status: task.status,
      priority: task.priority,
      ...assignmentOf(task),
      saved: saved.saved,
      note: placedNote(task, asked.by) + EPIC_NOTE.created(asked.kind) + saved.unsaved,
    },
    rev,
    task,
  );
}

/** A task copied: what it came from, and what it left at its default. */
export function copiedAnswer(copy: Written, source: string, left: readonly NotCarried[], saved: Saved, rev: number | null): Answer {
  return answered(
    {
      id: copy.id,
      copiedFrom: source,
      ...assignmentOf(copy),
      status: copy.status,
      priority: copy.priority,
      saved: saved.saved,
      note: copiedNote(source, copy.status === "backlog", left) + saved.unsaved,
    },
    rev,
    copy,
  );
}

/** The number of the comment a write has just added: the thread's last. */
const lastComment = (task: Written) => task.comments[task.comments.length - 1]?.n ?? 0;

/** A task changed: what of it changed, the number of the comment that came
 * with it, and where it stands. */
export function changedAnswer(task: Written, changed: readonly TaskField[], commented: boolean, saved: Saved, rev: number | null): Answer {
  return answered(
    {
      id: task.id,
      changed,
      ...(commented ? { comment: lastComment(task) } : {}),
      status: task.status,
      ...assignmentOf(task),
      priority: task.priority,
      saved: saved.saved,
      ...(saved.saved ? {} : { note: saved.unsaved.trim() }),
    },
    rev,
    task,
  );
}

/** A comment added: its number in the thread. */
export function commentedAnswer(task: Written, saved: Saved, rev: number | null): Answer {
  return answered(
    { id: task.id, ...assignmentOf(task), n: lastComment(task), saved: saved.saved, ...(saved.saved ? {} : { note: saved.unsaved.trim() }) },
    rev,
    task,
  );
}
