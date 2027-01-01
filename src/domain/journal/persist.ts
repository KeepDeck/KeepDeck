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

export interface DecodedJournal {
  events: JournalLine[];
  /** Unparseable or torn lines. Their missing facts must remain detectable. */
  garbage: number;
  /** Well-formed lines this build doesn't understand (a newer build's event
   * kind or version). Their data would be LOST by a compaction rewrite, so
   * any foreign line vetoes compaction. */
  foreign: number;
}

/** Decode loaded lines defensively: fold what this build understands, count
 * the rest by failure kind. Never throws. */
export function decodeJournalLines(lines: string[]): DecodedJournal {
  const events: JournalLine[] = [];
  let garbage = 0;
  let foreign = 0;
  for (const line of lines) {
    let parsed: unknown;
    try {
      parsed = JSON.parse(line);
    } catch {
      garbage++;
      continue;
    }
    const event = readJournalEvent(parsed);
    if (event === null) garbage++;
    else if (event === "foreign") foreign++;
    else events.push(event);
  }
  return { events, garbage, foreign };
}

function readJournalEvent(value: unknown): JournalLine | "foreign" | null {
  if (!isJsonRecord(value)) return null;
  const { e, v, wsId } = value;
  if (typeof e !== "string" || typeof v !== "number") return null;
  if (typeof wsId !== "string" || wsId === "") return null;
  const known = e === "bound" || e === "sealed" || e === "deleted" ||
    e === "wsDeleted" || e === "ran" || e === "record";
  if (!known || v !== 1) return "foreign";
  switch (e) {
    case "bound": {
      const record = readRecordBase(value.record);
      if (!record) return null;
      const paneId = isJsonRecord(value.record) ? value.record.paneId : undefined;
      if (typeof paneId !== "string") return null;
      return { e, v: 1, wsId, record: { ...record, paneId } };
    }
    case "sealed":
    case "deleted":
    case "ran": {
      const { sessionId, agent, at } = value;
      if (typeof sessionId !== "string" || !sessionId || typeof at !== "string") return null;
      // A broken agent must never turn a targeted deletion into a legacy one.
      if (agent !== undefined && (typeof agent !== "string" || !agent)) return null;
      const key = { v: 1, wsId, sessionId, ...(agent !== undefined && { agent }) } as const;
      if (e === "deleted") return { e, ...key, at };
      if (e === "ran") {
        const ran = readRan(value);
        return ran && { e, ...key, ...ran };
      }
      return { e, ...key, at, ...(typeof value.title === "string" && { title: value.title }) };
    }
    case "wsDeleted": {
      if (typeof value.at !== "string") return null;
      return { e, v: 1, wsId, at: value.at };
    }
    case "record": {
      const record = readSessionRecord(value.record);
      return record ? { e, v: 1, wsId, record } : null;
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
