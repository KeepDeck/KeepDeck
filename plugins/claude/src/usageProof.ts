import {
  asFiniteNumber,
  asNonEmptyString,
  type FsEntry,
  type PluginFs,
  type SessionFiles,
  type SessionRow,
  type SessionTotal,
  type StoreRow,
  type TailWatch,
  type UsageProof,
} from "@keepdeck/plugin-api";
import { CLAUDE_PROJECTS } from "./history";
import { CLAUDE_CALLS, CLAUDE_DATES, CLAUDE_TOTALS, claudeTotals } from "./usage";

/**
 * All of a session's running totals and starts, out of its own transcript.
 *
 * A total carries no time, so the dated rows around it tell when it was
 * written: it is booked by the last one that is no message, and it holds what
 * was spent up to the last one of any kind. So every dated row is asked for,
 * with its date and nothing else, and a message is told from the rest.
 */
const MESSAGE: TailWatch = { ...CLAUDE_CALLS, keep: ["timestamp"] };
/** A hook that ran, whatever came of it: a start whose hook failed is one. */
const HOOK: TailWatch = {
  match: [{ key: "attachment.hookName" }],
  keep: ["timestamp", "attachment.hookName"],
  lane: "calls",
};
const DATED: TailWatch = { match: CLAUDE_DATES.match, keep: CLAUDE_DATES.keep, lane: CLAUDE_DATES.lane };

const WATCHES: readonly TailWatch[] = [MESSAGE, CLAUDE_TOTALS, HOOK, DATED];

const SESSION_START = "SessionStart";

/** How a hook says the session was started: `resume` of `SessionStart:resume`,
 * nothing of the bare name; null for any other hook. */
function startName(hook: string | undefined): string | null {
  if (hook === SESSION_START) return "";
  return hook?.startsWith(`${SESSION_START}:`) ? hook.slice(SESSION_START.length + 1) : null;
}

function readRows(rows: readonly StoreRow[]): SessionRow[] {
  const told: SessionRow[] = [];
  /** The last dated row, and the last that is no message. */
  let behind: number | null = null;
  let dated: Record<string, unknown> | null = null;
  /** The totals no dated row stands behind yet. */
  let last: SessionTotal[] = [];
  for (const { watch, record } of rows) {
    const kind = WATCHES[watch];
    if (kind === CLAUDE_TOTALS) {
      const began = asFiniteNumber(record.startTime);
      if (began === undefined) continue;
      const running = asFiniteNumber(record.totalDuration) ?? null;
      const total = { kind: "total" as const, began, counts: claudeTotals(record, dated), behind, next: null, running };
      last.push(total);
      told.push(total);
      continue;
    }
    const stamp = asNonEmptyString(record.timestamp);
    const at = stamp === undefined ? null : asFiniteNumber(Date.parse(stamp)) ?? null;
    if (stamp !== undefined) {
      for (const total of last) total.next = at;
      last = [];
      behind = at;
      if (kind !== MESSAGE) dated = record;
    }
    const name = kind === HOOK ? startName(asNonEmptyString(record["attachment.hookName"])) : null;
    if (name !== null) told.push({ kind: "start", at, name });
  }
  return told;
}

const TRANSCRIPT = ".jsonl";

/** A session's transcript lies in the folder of the project it was started
 * in, under its own id. One folder that cannot be listed says nothing of the
 * others. A link is told as one, not as what it leads to: it is looked into
 * like a folder or a file of its own. */
async function transcripts(fs: Pick<PluginFs, "readDir">): Promise<SessionFiles> {
  const bySession = new Map<string, string[]>();
  let complete = true;
  const list = (folder: string) =>
    fs.readDir(folder).catch((): FsEntry[] => {
      complete = false;
      return [];
    });
  for (const project of await list(CLAUDE_PROJECTS)) {
    if (project.kind === "file") continue;
    for (const { kind, name, path } of await list(project.path)) {
      if (kind === "dir" || !name.endsWith(TRANSCRIPT)) continue;
      const id = name.slice(0, -TRANSCRIPT.length);
      bySession.set(id, [...(bySession.get(id) ?? []), path]);
    }
  }
  return { bySession, complete };
}

export const claudeUsageProof = (fs: Pick<PluginFs, "readDir">): UsageProof => ({
  watches: WATCHES,
  files: () => transcripts(fs),
  read: readRows,
});
