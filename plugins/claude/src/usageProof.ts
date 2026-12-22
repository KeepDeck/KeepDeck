import {
  asFiniteNumber,
  asNonEmptyString,
  type PluginFs,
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
const TOTAL: TailWatch = { ...CLAUDE_TOTALS, keep: [...CLAUDE_TOTALS.keep, "totalDuration"] };
/** A hook that ran, whatever came of it: a start whose hook failed is one. */
const HOOK: TailWatch = {
  match: [{ key: "attachment.hookName" }],
  keep: ["timestamp", "attachment.hookName"],
  lane: "calls",
};
const DATED: TailWatch = { match: CLAUDE_DATES.match, keep: CLAUDE_DATES.keep, lane: CLAUDE_DATES.lane };

const WATCHES: readonly TailWatch[] = [MESSAGE, TOTAL, HOOK, DATED];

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
    if (kind === TOTAL) {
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

/** Where a session's transcript lies: in the folder of the project it was
 * started in, under its own id. */
async function transcripts(fs: Pick<PluginFs, "readDir">, sessionId: string): Promise<string[]> {
  const projects = (await fs.readDir(CLAUDE_PROJECTS)).filter((entry) => entry.kind === "dir");
  const found: string[] = [];
  for (const project of projects) {
    // One folder that cannot be read says nothing of the others.
    const files = await fs.readDir(project.path).catch(() => []);
    found.push(...files.filter((file) => file.kind === "file" && file.name === `${sessionId}.jsonl`).map((file) => file.path));
  }
  return found;
}

export const claudeUsageProof = (fs: Pick<PluginFs, "readDir">): UsageProof => ({
  watches: WATCHES,
  files: (sessionId) => transcripts(fs, sessionId),
  read: readRows,
});
