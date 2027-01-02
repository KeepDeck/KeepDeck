import { journalRows, type JournalRecords, type SessionRecord } from "../../journal";
import { sameDirectory } from "./claims";

/** The project's recorded sessions split by where they ran: `own` in
 * the team's directory — what an empty team's list pins first — and
 * `other` everywhere else, drawn with the rest of the index. None dropped:
 * a record the index does not know is found nowhere else. */
export function teamJournalLanes(
  journal: JournalRecords,
  projectId: string,
  teamCwd: string,
): { own: SessionRecord[]; other: SessionRecord[] } {
  const own: SessionRecord[] = [];
  const other: SessionRecord[] = [];
  for (const record of journalRows(journal, projectId)) {
    (record.cwd !== "" && sameDirectory(record.cwd, teamCwd) ? own : other).push(record);
  }
  return { own, other };
}
