import { errorMessage, type SessionFiles, type UsageProof } from "@keepdeck/plugin-api";
import type { UsageSessionFile } from "../ipc/generated/usage/UsageSessionFile";
import { log } from "../ipc/log";
import { readEveryRow, savedTotals } from "../ipc/usage";

/** The files of the agent's sessions; none, and not all of them, where the
 * agent cannot say. */
export async function foundFiles(proof: UsageProof): Promise<SessionFiles> {
  try {
    return await proof.files();
  } catch (error) {
    log.warn("web:usage", `the files of an agent's sessions cannot be looked for: ${errorMessage(error)}`);
    return { bySession: new Map(), complete: false };
  }
}

/** What the files of a session say of its totals and starts: the agent's own
 * first, then what was saved of them. Which one proves anything is the
 * ledger's to say; a file that cannot be read says nothing. */
export async function sessionFiles(proof: UsageProof, sessionId: string): Promise<UsageSessionFile[]> {
  const own = (await foundFiles(proof)).bySession.get(sessionId) ?? [];
  const saved = await savedTotals(sessionId);
  const files: UsageSessionFile[] = [];
  // One after the other: each can be tens of thousands of rows.
  for (const path of saved === null ? own : [...own, saved]) {
    files.push({ rows: proof.read(await readEveryRow(path, proof.watches)) });
  }
  return files;
}
