/**
 * The sessions a task is named in, on its card: the trace of the work done
 * on it. Which they are is the session index's answer; who ran there and for
 * which team is the journal's record; this says how they read.
 */
import type { AgentIcon, AgentInfo } from "../../domain/agents";
import { joinJournalRow, rowKeyOf, rowOfJoined, type BoundSessionRow, type SessionRecord } from "../../domain/journal";
import { snippetParts, type SnippetPart } from "../history/snippetParts";
import { momentOf, type Moment } from "./moment";

/** A session the index found the task named in. */
export interface NamedIn {
  agent: string;
  sessionId: string;
  reference: string;
  title: string | null;
  /** When it last moved, epoch ms. */
  mtime: number;
  /** Its text around the task's key, marked as the index marks it. */
  piece: string;
}

export interface TaskSession {
  key: string;
  agent: { label: string; icon: AgentIcon | undefined };
  title: string;
  /** The team it ran for, as it was called then; null on a record from
   * before teams. */
  team: string | null;
  when: Moment;
  parts: SnippetPart[];
  /** What its transcript is opened by. */
  row: BoundSessionRow;
}

export interface TaskSessionsView {
  heading: string;
  /** There are more than are shown without being asked for: the heading opens
   * them and folds them again. */
  folds: boolean;
  /** Folded now: `rows` is empty. */
  folded: boolean;
  rows: TaskSession[];
}

/** How many are shown without being asked for. */
const SHOWN_UNASKED = 3;

export const TASK_SESSIONS_WORDS = {
  heading: "Sessions",
  /** The way out of a transcript opened from the card. */
  back: (taskId: string) => `Back to ${taskId}`,
};

/** The sessions of `records` named in `mentions`, the last to move first; or
 * null when there are none, and the card says nothing of sessions. `open`:
 * the person opened them, when there are more than fit unasked. */
export function taskSessionsView(
  records: readonly SessionRecord[],
  mentions: readonly NamedIn[],
  agents: readonly AgentInfo[],
  now: number,
  open: boolean,
): TaskSessionsView | null {
  const recorded = new Map(records.map((record) => [rowKeyOf(record), record]));
  const found = mentions.flatMap((mention) => {
    const record = recorded.get(rowKeyOf(mention));
    return record === undefined ? [] : [{ mention, record }];
  });
  if (found.length === 0) return null;
  const folds = found.length > SHOWN_UNASKED;
  const folded = folds && !open;
  return {
    heading: folds ? `${TASK_SESSIONS_WORDS.heading} ${found.length}` : TASK_SESSIONS_WORDS.heading,
    folds,
    folded,
    rows: folded
      ? []
      : found
          .sort((a, b) => b.mention.mtime - a.mention.mtime)
          .map(({ mention, record }): TaskSession => {
            const agent = agents.find((one) => one.id === record.agent);
            const row = rowOfJoined(joinJournalRow(record, { kind: "hit", reference: mention.reference, title: mention.title, mtime: mention.mtime }, agent?.label, false));
            return {
              key: rowKeyOf(record),
              agent: { label: agent?.label ?? record.agent, icon: agent?.icon },
              // As the sessions browser names one with no title.
              title: row.title ?? row.sessionId,
              team: record.team ?? null,
              when: momentOf(mention.mtime, now),
              parts: snippetParts(mention.piece),
              row,
            };
          }),
  };
}
