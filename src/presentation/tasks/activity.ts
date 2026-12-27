/**
 * The open task's activity: what was done to it, oldest first, a sentence
 * for each entry of its log, after the one that says who made it.
 */
import type { Change } from "../../ipc/generated/tasks/Change";
import type { LogChange } from "../../ipc/generated/tasks/LogChange";
import type { TaskHead } from "../../ipc/generated/tasks/TaskHead";
import { momentOf, type Moment } from "./moment";
import { PRIORITY_LABEL, authorName, shownName, toStatusWords } from "./words";

/** One line of the activity. */
export interface FeedChange {
  kind: "change";
  key: string;
  who: string;
  text: string;
  at: Moment;
  /** What an edit of the brief changed: its line opens it. Null for any
   * other change, and for an edit whose earlier text was not kept. */
  brief: BriefEdit | null;
}

/** An earlier version of the brief and the one that replaced it. */
export interface BriefEdit {
  /** The earlier one's number. */
  v: number;
  was: string;
  now: string;
}

/** Edits one author made in a row, told as one line until it is opened. */
export interface FeedRun {
  kind: "run";
  /** Its first edit's: a run that grows is the same run. */
  key: string;
  who: string;
  /** "made 4 changes". */
  text: string;
  /** When the last of them was made. */
  at: Moment;
  changes: FeedChange[];
}

/** An entry of the activity as `foldRuns` takes it: who made it, when, and
 * whether it is an event of its own, which no run holds and which ends the
 * one before it. */
export interface Entry {
  key: string;
  who: string;
  at: number;
  alone: boolean;
}

/** Edits of one author in a row, first to last. */
export interface Run<E extends Entry> {
  key: string;
  who: string;
  at: number;
  entries: E[];
}

/** What the log only names. */
export interface ChangeNames {
  /** An attached artifact's title, or its slug when nothing knows it. */
  artifact(slug: string): string;
  team?(id: string): string;
}

/** The text of the brief's version `v`; undefined for one not kept. */
type BriefText = (v: number) => string | undefined;

/** A run goes on while the next edit comes within this of the one before. */
const RUN_GAP_MS = 60_000;
/** Fewer edits than this stand as they are. */
const RUN_FOLDS_FROM = 3;

/** `entries`, oldest first, with each run of edits folded into one. The gap
 * is measured from the edit before, not from the run's first; one that is
 * negative — a clock stepped back — goes on. */
export function foldRuns<E extends Entry>(entries: readonly E[]): (E | Run<E>)[] {
  const runs: E[][] = [];
  for (const entry of entries) {
    const run = runs[runs.length - 1];
    const last = run?.[run.length - 1];
    const goesOn = last !== undefined && !last.alone && !entry.alone && last.who === entry.who && entry.at - last.at <= RUN_GAP_MS;
    if (goesOn) run.push(entry);
    else runs.push([entry]);
  }
  return runs.flatMap((run): (E | Run<E>)[] =>
    run.length < RUN_FOLDS_FROM ? run : [{ key: run[0].key, who: run[0].who, at: run[run.length - 1].at, entries: run }],
  );
}

/** A move along the ladder and a handover are told apart from the edits
 * around them, whether this build knows their values or not. */
function standsAlone(change: Change): boolean {
  const kind = change.kind === "unread" ? change.field : change.kind;
  return kind === "status" || kind === "transferred" || kind === "team";
}

/** The lines of `task`'s activity. A task made as a copy begins its log with
 * the mark of it, at the moment it was made: one act, one line. */
export function activityLines(
  task: Pick<TaskHead, "author" | "authorTeamId" | "created">,
  log: readonly LogChange[],
  names: ChangeNames,
  briefText: BriefText,
  person: string,
  now: number,
): (FeedChange | FeedRun)[] {
  const first = log.length > 0 && log[0].at === task.created && log[0].change.kind === "copiedFrom" ? log[0].change : null;
  const keyOf = changeKeys();
  const entries = [
    {
      key: "created",
      who: shownName(task.author, person, task.authorTeamId && (names.team?.(task.authorTeamId) ?? task.authorTeamId)),
      text: first === null ? "created the task" : `created it as a copy of ${first.id}`,
      at: task.created,
      brief: null,
      alone: true,
    },
    ...(first === null ? log : log.slice(1)).map((entry) => ({
      key: keyOf(entry),
      who: authorName(entry.by, names.team),
      text: entryWords(entry, names),
      at: entry.at,
      brief: briefEditOf(entry.change, briefText),
      alone: standsAlone(entry.change),
    })),
  ];
  const lineOf = ({ key, who, text, at, brief }: (typeof entries)[number]): FeedChange => ({ kind: "change", key, who, text, at: momentOf(at, now), brief });
  return foldRuns(entries).map((one) =>
    "entries" in one
      ? { kind: "run", key: one.key, who: one.who, text: `made ${one.entries.length} changes`, at: momentOf(one.at, now), changes: one.entries.map(lineOf) }
      : lineOf(one),
  );
}

function briefEditOf(change: Change, briefText: BriefText): BriefEdit | null {
  if (change.kind !== "body" || change.versions === null) return null;
  const was = briefText(change.versions.was);
  const now = briefText(change.versions.now);
  return was === undefined || now === undefined ? null : { v: change.versions.was, was, now };
}

/** Keys for the entries of one log, asked in its order. A change's key is
 * what it is — its moment and field, counted among its twins — never its
 * place, so a line keeps its key whatever comes before it. */
function changeKeys(): (entry: LogChange) => string {
  const seen = new Map<string, number>();
  return ({ at, change }) => {
    const base = `change-${at}-${change.kind === "unread" ? change.field : change.kind}`;
    const n = seen.get(base) ?? 0;
    seen.set(base, n + 1);
    return n === 0 ? base : `${base}-${n}`;
  };
}

/** What one entry says after its author's name. A parent that work under it
 * put in progress names that task: nobody moved the parent itself. */
function entryWords({ change, raisedBy }: LogChange, names: ChangeNames): string {
  const words = changeWords(change, names);
  return raisedBy === undefined ? words : `${words} because of ${raisedBy}`;
}

/** What one change says after its author's name. */
export function changeWords(change: Change, names: ChangeNames): string {
  switch (change.kind) {
    case "status":
      return `moved it ${toStatusWords(change.now)}`;
    case "assignee":
      return change.now === null ? "unassigned it" : `assigned it to ${change.now}`;
    case "priority":
      return `set the priority to ${PRIORITY_LABEL[change.now]}`;
    case "title":
      return `renamed it, was “${change.was}”`;
    case "labels":
      return setWords("label", change.was, change.now);
    case "blockedBy":
      return setWords("blocker", change.was, change.now);
    case "artifacts":
      return setWords("artifact", change.was, change.now, names.artifact);
    case "body": {
      // A brief edit from the first builds names no versions: its earlier
      // text was never kept.
      const { versions } = change;
      return versions === null ? "edited the brief (its earlier text was not kept)" : `edited the brief (v${versions.was} → v${versions.now})`;
    }
    case "parent":
      if (change.was === null) return `put it under ${change.now ?? "—"}`;
      if (change.now === null) return `took it out from under ${change.was}`;
      return `moved it from under ${change.was} to under ${change.now}`;
    case "copiedFrom":
      return `copied it from ${change.id}`;
    case "copiedTo":
      return `copied it to ${change.id}`;
    case "team": {
      const team = (id: string) => names.team?.(id) ?? id;
      if (change.now === null) return change.was === null ? "returned it to the project" : `returned it from ${team(change.was)} to the project`;
      return change.was === null ? `assigned it to ${team(change.now)}` : `reassigned it from ${team(change.was)} to ${team(change.now)}`;
    }
    case "transferred":
      return `moved it from ${change.from} to ${change.to}`;
    case "unread":
      // Values this build does not know: that something was done is all it
      // can say.
      return "changed the task";
  }
}

/** What moved in a set of `noun`s — never the two sets side by side. With
 * nothing put in or taken out, it is their order that changed. */
function setWords(noun: string, was: readonly string[], now: readonly string[], named: (id: string) => string = (id) => id): string {
  const moved = (verb: string, ids: readonly string[]) =>
    ids.length === 0 ? [] : [`${verb} ${noun}${ids.length === 1 ? "" : "s"} ${ids.map(named).join(", ")}`];
  const said = [
    ...moved("added", now.filter((id) => !was.includes(id))),
    ...moved("removed", was.filter((id) => !now.includes(id))),
  ];
  return said.length === 0 ? `reordered the ${noun}s` : said.join(", ");
}
