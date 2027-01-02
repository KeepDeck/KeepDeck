import { modelChoiceOf } from "../agents";
import type { JournalEvent, JournalLine, Ran, SessionRecord, SessionRecordBase } from "./sessionLog";
import { isJsonRecord } from "@keepdeck/plugin-api";

/**
 * The `journal.jsonl` line codec. One event per line; each line carries its
 * own `v`, so events version independently — a build that meets a line it
 * doesn't understand skips it instead of quarantining the file (the log's
 * failure mode is per-line, not all-or-nothing like a JSON document).
 */

export function encodeJournalEvent(event: JournalEvent): string {
  return JSON.stringify(event);
}

/** Decode loaded lines defensively: fold what this build understands, count
 * the rest by failure kind, and flag lines that must survive a rewrite. */
export function decodeJournalLines(lines: string[]) {
  const events: JournalLine[] = [];
  let garbage = 0;
  let foreign = 0;
  const cleanupLines = lines.map((line) => {
    let parsed: unknown;
    try {
      parsed = JSON.parse(line);
    } catch {
      garbage++;
      return { kind: "protected", project: null } as const;
    }
    const event = readJournalEvent(parsed);
    if (event === null) garbage++;
    else if (event === "foreign") foreign++;
    else events.push(event);
    if (event === null || event === "foreign" || !sameJournalValue(withoutStoredBefore(parsed, event), event)) {
      const project = isJsonRecord(parsed) && typeof parsed.projectId === "string" ? parsed.projectId : null;
      return { kind: "protected", project } as const;
    }
    const kind = event.e === "projectDeleted" || event.e === "projectClosing" ? "close" : "history";
    return { kind, project: event.projectId } as const;
  });
  return { events, cleanupLines, garbage, foreign };
}

// Previous snapshots could write the transient `before` flag. It is known
// data even though the cold fold deliberately clears it.
function withoutStoredBefore(raw: unknown, event: JournalLine): unknown {
  if ((event.e !== "record" && event.e !== "bound") || !event.record.ran ||
      !isJsonRecord(raw) || !isJsonRecord(raw.record) || !isJsonRecord(raw.record.ran) ||
      raw.record.ran.before !== true) return raw;
  const { before: _before, ...ran } = raw.record.ran;
  return { ...raw, record: { ...raw.record, ran } };
}

/** A readable event can still have fields this build would discard. */
function sameJournalValue(raw: unknown, decoded: unknown): boolean {
  if (!isJsonRecord(raw) || !isJsonRecord(decoded)) return raw === decoded;
  const entries = Object.entries(raw);
  return entries.length === Object.keys(decoded).length &&
    entries.every(([key, value]) => Object.prototype.hasOwnProperty.call(decoded, key) && sameJournalValue(value, decoded[key]));
}

function readJournalEvent(value: unknown): JournalLine | "foreign" | null {
  if (!isJsonRecord(value)) return null;
  const { e, v, projectId } = value;
  if (typeof e !== "string" || typeof v !== "number") return null;
  if (typeof projectId !== "string" || projectId === "") return null;
  const known = e === "bound" || e === "sealed" || e === "deleted" ||
    e === "projectDeleted" || e === "projectClosing" || e === "ran" || e === "record";
  if (!known || v !== 1) return "foreign";
  switch (e) {
    case "bound": {
      const record = readRecordBase(value.record);
      if (!record) return null;
      const paneId = isJsonRecord(value.record) ? value.record.paneId : undefined;
      if (typeof paneId !== "string") return null;
      return { e, v: 1, projectId, record: { ...record, paneId } };
    }
    case "sealed":
    case "deleted":
    case "ran": {
      const { sessionId, agent, at } = value;
      if (typeof sessionId !== "string" || !sessionId || typeof at !== "string") return null;
      // A broken agent must never turn a targeted deletion into a legacy one.
      if (agent !== undefined && (typeof agent !== "string" || !agent)) return null;
      const key = { v: 1, projectId, sessionId, ...(agent !== undefined && { agent }) } as const;
      if (e === "deleted") return { e, ...key, at };
      if (e === "ran") {
        const ran = readRan(value);
        return ran && { e, ...key, ...ran };
      }
      return { e, ...key, at, ...(typeof value.title === "string" && { title: value.title }) };
    }
    case "projectDeleted":
    case "projectClosing": {
      if (typeof value.at !== "string") return null;
      return { e, v: 1, projectId, at: value.at };
    }
    case "record": {
      const record = readSessionRecord(value.record);
      return record ? { e, v: 1, projectId, record } : null;
    }
  }
}

function readRan(value: unknown): Ran | null {
  if (!isJsonRecord(value) || typeof value.at !== "string") return null;
  const choice = modelChoiceOf(value.choice);
  return choice && { choice, at: value.at };
}

function readRecordBase(value: unknown): SessionRecordBase | null {
  if (!isJsonRecord(value)) return null;
  const { agent, sessionId, cwd, boundAt } = value;
  if (
    typeof agent !== "string" || agent === "" ||
    typeof sessionId !== "string" ||
    sessionId === "" ||
    typeof cwd !== "string" ||
    typeof boundAt !== "string"
  ) {
    return null;
  }
  const ran = readRan(value.ran);
  return {
    agent,
    sessionId,
    cwd,
    boundAt,
    ...(ran && { ran }),
    ...(typeof value.branch === "string" && { branch: value.branch }),
    ...(typeof value.teamId === "string" && value.teamId && { teamId: value.teamId }),
    ...(typeof value.team === "string" && value.team && { team: value.team }),
    ...(value.yolo === true && { yolo: true }),
    ...(typeof value.title === "string" && { title: value.title }),
    ...(typeof value.transcriptPath === "string" && {
      transcriptPath: value.transcriptPath,
    }),
  };
}

function readSessionRecord(value: unknown): SessionRecord | null {
  const base = readRecordBase(value);
  if (!base || !isJsonRecord(value)) return null;
  if (value.state === "live" && typeof value.paneId === "string") {
    return { ...base, state: "live", paneId: value.paneId };
  }
  if (value.state === "closed" && typeof value.endedAt === "string") {
    return { ...base, state: "closed", endedAt: value.endedAt };
  }
  return null;
}

/** Lines beyond which a mostly superseded log is rewritten at boot. */
const COMPACT_MIN_LINES = 256;
/** How many no-longer-contributing lines the log may carry before compaction
 * pays for itself. */
const COMPACT_SLACK = 512;

/** Whether a boot-time compaction rewrite is worth it: the log is long AND
 * mostly superseded. Rewriting an incomplete file would erase evidence of
 * missing records, making the next read look complete. */
export function shouldCompactJournal(
  lineCount: number,
  recordCount: number,
  incomplete: boolean,
): boolean {
  if (incomplete) return false;
  if (lineCount < COMPACT_MIN_LINES) return false;
  return lineCount - recordCount > COMPACT_SLACK;
}
