import { sameSession, type JournalRecords, type SessionHandle, type SessionRecord } from "../../domain/journal";
import type { RecordedStart } from "../../ipc/generated/lifecycle/RecordedStart";

export function recordedStart({ agent, sessionId, cwd, branch, teamId, boundAt }: SessionRecord): RecordedStart {
  return { agent, sessionId, cwd, branch, teamId, boundAt };
}

/** Read the owner's folded journal, including bindings still awaiting a flush. */
export function currentBindings(journal: JournalRecords, workspace: string, key: Pick<SessionHandle, "agent" | "sessionId">): RecordedStart[] {
  return (journal[workspace] ?? []).filter(row => sameSession(row, key)).map(recordedStart);
}
