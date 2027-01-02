import type { ModelChoice } from "@keepdeck/plugin-api";
import { sameModelChoice, type AgentType } from "../agents";

/**
 * The project session journal: which agent sessions ran in each project,
 * surviving pane close so they can be listed, resumed and forked later.
 *
 * The journal is bookkeeping over reporter-delivered identity — it records
 * only sessions the pane's own agent process reported ([F7]/[F8] bindings)
 * and is NEVER the revive source (that stays `Pane.session`). State lives as
 * a fold of [`JournalEvent`]s; the same events are appended verbatim to
 * `journal.jsonl` (one JSON line each), so load = fold, save = append.
 */

export interface SessionRecordBase {
  agent: AgentType;
  sessionId: string;
  /** The directory the session ran in (the pane's execution cwd at bind
   * time) — where a resume must happen for cwd-bound agents. */
  cwd: string;
  /** The pane's owned worktree branch, when it ran in one. */
  branch?: string;
  /** Team of the latest binding in this project. Older bindings may
   * have only the display name, which can change or be reused. */
  teamId?: string;
  /** Name at binding time, for display only. */
  team?: string;
  /** The pane ran with permission prompts disabled — a resume must too. */
  yolo?: boolean;
  /** Human name for the row: the pane's display title, frozen when the
   * record seals. Absent when the pane never got one. */
  title?: string;
  /** The session's transcript/rollout file when the reporter delivered it. */
  transcriptPath?: string;
  /** ISO instant the session was FIRST bound to a pane. A re-report of the
   * same id keeps it — the agents' hooks fire again on every resume, `/clear`
   * and compaction, and re-stamping made each one a record that differed from
   * itself, so nothing deduped and every one reached disk. The moment a
   * session was bound does not change because its agent compacted. */
  boundAt: string;
  /** The model and the effort it last ran on, as its agent said, and since
   * when. Absent when the agent never said. */
  ran?: Ran;
}

export interface Ran {
  choice: ModelChoice;
  at: string;
  /** Said before the conversation was bound anew. It may have run on another
   * in another project since, so its next word is news though it is the
   * same. Of this run only: the file does not give it back. */
  before?: true;
}

/** Live-vs-closed is a state, not parallel optional fields: a `live` record
 * tracks the pane still running the session; a `closed` one is history. */
export type SessionRecord =
  | (SessionRecordBase & { state: "live"; paneId: string })
  | (SessionRecordBase & { state: "closed"; endedAt: string });

/** What the resume/fork flows actually consume — the session's identity and
 * shape, WITHOUT the journal's lifecycle fields. Journal records satisfy it
 * structurally; non-journal producers (the search browser) build it honestly
 * instead of fabricating boundAt/state, and a future field the flows depend
 * on fails the build at every producer rather than silently vanishing. */
export type SessionHandle = Pick<
  SessionRecordBase,
  "agent" | "sessionId" | "cwd" | "branch" | "yolo" | "title" | "transcriptPath"
>;

/** A search-index hit as the [`SessionHandle`] the resume/fork flows consume
 * — no fabricated journal lifecycle fields. The transcript path comes from
 * the index EXPLICITLY (the plugin's `describe` declared it) — the ref stays
 * the opaque handle it claims to be. Structural input, so the ipc layer's
 * `SearchHit` satisfies it without this domain importing ipc. */
export function handleFromHit(hit: {
  agent: string;
  sessionId: string;
  cwd: string;
  title: string | null;
  transcriptPath: string | null;
}): SessionHandle {
  return {
    agent: hit.agent,
    sessionId: hit.sessionId,
    cwd: hit.cwd,
    ...(hit.title !== null && { title: hit.title }),
    ...(hit.transcriptPath !== null && { transcriptPath: hit.transcriptPath }),
  };
}

/** A session id belongs to one agent's store within a project. */
export type JournalRecords = Record<string, SessionRecord[]>;

type SessionChange = { v: 2; projectId: string; sessionId: string } & (
  | { e: "sealed"; title?: string; at: string }
  | { e: "deleted"; at: string }
  | ({ e: "ran" } & Ran)
);

/** Early lines omitted the agent on changes to an existing record, and keep
 * doing so once the host has upgraded them. Only the file reader accepts
 * those. Every new change names its agent. */
export type JournalLine = Exclude<JournalEvent, SessionChange> | (SessionChange & { agent?: AgentType });

export type JournalEvent =
  | {
      e: "bound";
      v: 2;
      projectId: string;
      record: SessionRecordBase & { paneId: string };
    }
  | (SessionChange & { agent: AgentType })
  | { e: "projectDeleted"; v: 2; projectId: string; at: string }
  | { e: "projectClosing"; v: 2; projectId: string; at: string }
  /** A full record verbatim — written ONLY by compaction, which rewrites the
   * log as the folded state (a closed record can't be expressed as
   * bound+sealed: its `paneId` is gone). */
  | { e: "record"; v: 2; projectId: string; record: SessionRecord };

/**
 * The journal slice of deck state: the folded records plus the outbox —
 * events applied to `records` but not yet appended to `journal.jsonl`. The
 * persistence hook drains `tail` in order and trims it via [`flushJournalTail`].
 */
export interface JournalSlice {
  records: JournalRecords;
  tail: JournalEvent[];
}

export const emptyJournal: JournalSlice = { records: {}, tail: [] };

/** One fold step. Unknown projects/sessions no-op (events can outlive their
 * subjects); an event that changes nothing returns the SAME records ref, so
 * reducer transitions stay no-op-transparent. */
export function applyJournalEvent(
  records: JournalRecords,
  event: JournalEvent,
): JournalRecords {
  const list = records[event.projectId] ?? [];
  if (event.e === "projectDeleted" || event.e === "projectClosing") {
    return event.projectId in records ? withoutProject(records, event.projectId) : records;
  }
  const key = "record" in event ? event.record : event;
  const idx = list.findIndex((r) => sameSession(r, key));
  const prior = idx >= 0 ? list[idx] : undefined;
  const next = recordAfter(prior, event);
  if (next === prior) return records;
  if (next) return { ...records, [event.projectId]: idx >= 0 ? replaceAt(list, idx, next) : [...list, next] };
  const rest = list.filter((_, i) => i !== idx);
  return rest.length > 0 ? { ...records, [event.projectId]: rest } : withoutProject(records, event.projectId);
}

/** An event about one conversation. */
type SessionEvent = Exclude<JournalLine, { e: "projectDeleted" | "projectClosing" }>;

export function sameSession(record: SessionRecord, key: Pick<SessionRecord, "agent" | "sessionId">): boolean {
  return record.agent === key.agent && record.sessionId === key.sessionId;
}

function withoutProject(records: JournalRecords, projectId: string): JournalRecords {
  const { [projectId]: _gone, ...rest } = records;
  return rest;
}

/** What `event` makes of its conversation's record: the SAME one when nothing
 * changes, none once it is deleted. */
function recordAfter(prior: SessionRecord | undefined, event: SessionEvent): SessionRecord | undefined {
  const next = changed(prior, event);
  return prior && next && recordsEqual(prior, next) ? prior : next;
}

function changed(prior: SessionRecord | undefined, event: SessionEvent): SessionRecord | undefined {
  switch (event.e) {
    case "bound":
      return {
        ...event.record,
        // A re-bound record keeps the title its last seal froze (until the
        // next seal), the transcript path the reporter once delivered and
        // what it ran on — a resume-minted binding knows none of them.
        title: event.record.title ?? prior?.title,
        // The same pane says its binding again after a compaction.
        ...(prior?.state === "live" && prior.paneId === event.record.paneId ? prior.ran && { ran: prior.ran } : ranBefore(prior)),
        ...((event.record.transcriptPath ?? prior?.transcriptPath) !== undefined && {
          transcriptPath: event.record.transcriptPath ?? prior?.transcriptPath,
        }),
        state: "live",
      };
    case "sealed": {
      if (!prior) return undefined;
      const { paneId: _pane, ...base } =
        prior.state === "live" ? prior : { ...prior, paneId: "" };
      return {
        ...base,
        title: event.title ?? prior.title,
        state: "closed",
        endedAt: event.at,
      };
    }
    case "ran":
      return prior && { ...prior, ran: { choice: event.choice, at: event.at } };
    case "deleted":
      return undefined;
    case "record":
      return event.record;
  }
}

/** Immutable single-slot replacement (ES2020 target — no `Array.with`). */
function replaceAt(
  list: SessionRecord[],
  idx: number,
  value: SessionRecord,
): SessionRecord[] {
  const next = list.slice();
  next[idx] = value;
  return next;
}

/** What a conversation bound anew ran on when it was last bound here. */
function ranBefore(prior: SessionRecordBase | undefined): Pick<SessionRecordBase, "ran"> {
  return prior?.ran ? { ran: { ...prior.ran, before: true } } : {};
}

/** Whether a conversation says again what it said since it was bound: its
 * agent reports many times a turn, and the file takes only the news. Or says
 * what a later word has replaced: a report can wait for its binding while
 * another pane goes on with the conversation. */
function isNoNews(records: JournalRecords, event: JournalEvent): boolean {
  if (event.e !== "ran") return false;
  const ran = records[event.projectId]?.find((r) => sameSession(r, event))?.ran;
  return ran !== undefined && (event.at < ran.at || (!ran.before && sameModelChoice(ran.choice, event.choice)));
}

function recordsEqual(a: SessionRecord, b: SessionRecord): boolean {
  return (
    a.state === b.state &&
    sameSession(a, b) &&
    a.cwd === b.cwd &&
    a.branch === b.branch &&
    a.teamId === b.teamId &&
    a.yolo === b.yolo &&
    a.title === b.title &&
    a.transcriptPath === b.transcriptPath &&
    a.boundAt === b.boundAt &&
    a.ran?.at === b.ran?.at &&
    a.ran?.before === b.ran?.before &&
    sameModelChoice(a.ran?.choice, b.ran?.choice) &&
    (a.state === "live" ? b.state === "live" && a.paneId === b.paneId : true) &&
    (a.state === "closed" ? b.state === "closed" && a.endedAt === b.endedAt : true)
  );
}

/** Apply an event to the slice: records fold + the event queued for append.
 * A no-op event (nothing changed) queues nothing and returns the SAME slice. */
export function withJournalEvent(
  journal: JournalSlice,
  event: JournalEvent,
): JournalSlice {
  if (isNoNews(journal.records, event)) return journal;
  const records = applyJournalEvent(journal.records, event);
  if (records === journal.records && event.e !== "projectClosing") return journal;
  return { records, tail: [...journal.tail, event] };
}

interface ProjectLog {
  /** Order by first insertion, even when two agents' bindings interleave. */
  rows: Map<number, SessionRecord>;
  byId: Map<string, Map<AgentType, number>>;
}

/** Index the file as it is read. An old change without an agent can name
 * only the sole owner of that id at that point in the log. */
export function foldJournal(events: JournalLine[]) {
  const folded = new Map<string, ProjectLog>();
  const ambiguous: { projectId: string; sessionId: string }[] = [];
  for (const [line, event] of events.entries()) {
    const { projectId } = event;
    // The marker is written before the deck save. It has no effect on a
    // cold read: any project still on disk must recover its whole history.
    if (event.e === "projectClosing") continue;
    if (event.e === "projectDeleted") {
      folded.delete(projectId);
      continue;
    }
    const project: ProjectLog = folded.get(projectId) ?? { rows: new Map(), byId: new Map() };
    const key = "record" in event ? event.record : event;
    const { sessionId } = key;
    const owners = project.byId.get(sessionId) ?? new Map<AgentType, number>();
    const agent = key.agent ?? (owners.size === 1 ? owners.keys().next().value : undefined);
    if (agent === undefined) {
      ambiguous.push({ projectId, sessionId });
      continue;
    }
    const index = owners.get(agent) ?? line;
    const next = recordAfter(project.rows.get(index), event);
    if (next) {
      project.rows.set(index, next);
      project.byId.set(sessionId, owners.set(agent, index));
      folded.set(projectId, project);
    } else if (project.rows.delete(index)) {
      owners.delete(agent);
      if (!owners.size) project.byId.delete(sessionId);
      if (!project.rows.size) folded.delete(projectId);
    }
  }
  const records = Object.fromEntries([...folded].map(([id, project]) => [id, [...project.rows.values()]]));
  return { records, ambiguous };
}

/** The persistence hook appended the first `count` tail events to disk. */
export function flushJournalTail(
  journal: JournalSlice,
  count: number,
): JournalSlice {
  if (count <= 0) return journal;
  return { records: journal.records, tail: journal.tail.slice(count) };
}

/**
 * Fold the loaded journal into the slice at boot. Runs AFTER the deck itself
 * hydrated, so `liveProjectIds` is authoritative:
 * - only projects in the restored deck appear in its history index;
 * - loaded `live` records demote to `closed` (their processes died with the
 *   previous app run; a revived pane re-binding the same session flips its
 *   record back to live) — each demotion queues its `sealed` event so the
 *   file converges and the next boot folds them as closed already;
 * - records bound in THIS run before the load resolved win over their loaded
 *   versions, and take from those what they ran on until they say it anew.
 */
export function hydrateJournalSlice(
  current: JournalSlice,
  loaded: JournalRecords,
  liveProjectIds: ReadonlySet<string>,
  at: string,
  complete = true,
  recovered: JournalEvent[] = [],
): JournalSlice {
  // A recovered binding belongs to the previous run. Write it before its
  // boot seal and before any events that arrived during this read.
  const events = [...recovered];
  const records: JournalRecords = {};
  for (const [projectId, list] of Object.entries(loaded)) {
    if (!liveProjectIds.has(projectId)) continue;
    records[projectId] = list.map((r) => {
      if (r.state !== "live") return r;
      events.push({ e: "sealed", v: 2, projectId, agent: r.agent, sessionId: r.sessionId, at });
      const { paneId: _pane, ...base } = r;
      return { ...base, state: "closed", endedAt: at };
    });
  }
  // No append runs before hydration. Replay this run's entire outbox after
  // the previous run's seals, in exactly the order the file will see.
  return {
    records: current.tail.reduce(applyJournalEvent, records),
    // A partial read cannot authorize writing inferred seals or deletions.
    // Keep actual changes from this run in their original order.
    tail: complete ? [...events, ...current.tail] : current.tail,
  };
}

/** The folded state re-expressed as events — what compaction writes so the
 * rewritten log folds back to exactly these records. */
export function snapshotJournal(records: JournalRecords): JournalEvent[] {
  return Object.entries(records).flatMap(([projectId, list]) =>
    list.map((record): JournalEvent => ({ e: "record", v: 2, projectId, record })),
  );
}

/** The model and the effort a conversation last ran on, over every project
 * that has a record of it, in any of `journals`: the newest word counts. */
export function lastRan(
  journals: readonly JournalRecords[],
  agent: AgentType,
  sessionId: string,
): ModelChoice | undefined {
  let last: Ran | undefined;
  for (const record of journals.flatMap((records) => Object.values(records).flat())) {
    if (record.agent !== agent || record.sessionId !== sessionId || !record.ran) continue;
    if (!last || record.ran.at > last.at) last = record.ran;
  }
  return last?.choice;
}

/** A project's records, newest binding first — the history list's order.
 * "Newest" is when each session was FIRST bound (see `boundAt`), not when it
 * was last heard from: a long-lived session sorts by where it started. */
export function journalRows(
  records: JournalRecords,
  projectId: string,
): SessionRecord[] {
  const list = records[projectId] ?? [];
  return [...list].sort((a, b) => (a.boundAt < b.boundAt ? 1 : -1));
}
