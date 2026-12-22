import { useEffect, useMemo, useState } from "react";
import { errorMessage } from "@keepdeck/plugin-api";
import type { SessionRecord } from "../../domain/journal";
import { indexMentions, type SessionMention } from "../../ipc/history";
import { log } from "../../ipc/log";
import { askByStore } from "../useJournalEnrichment";
import type { BrowserSharedSeam } from "../useSessionsBrowser";

/** What the Tasks dialog reads of a workspace's sessions. */
export interface TaskSessionReads {
  /** The sessions its journal has. */
  records: readonly SessionRecord[];
  /** The session index and its transcripts, as the sessions browsers share
   * them. */
  index: Pick<BrowserSharedSeam, "storeId" | "revision" | "ensureFresh" | "transcript">;
}

const NONE: readonly SessionMention[] = [];

/** The recorded sessions that name the task `taskId` in their text: asked as
 * its card opens, and again each time the index or the journal has changed.
 * None until the answer is there, and none when the index refuses. */
export function useTaskSessions(taskId: string | null, { records, index }: TaskSessionReads): readonly SessionMention[] {
  const { storeId, revision, ensureFresh } = index;
  const [found, setFound] = useState<{ taskId: string; mentions: readonly SessionMention[] } | null>(null);
  const keys = useMemo(() => records.map(({ agent, sessionId }) => ({ agent, sessionId })), [records]);

  // The card declares its need as a sessions browser does; when a scan runs
  // is the index's to say.
  const open = taskId !== null;
  useEffect(() => {
    if (open) ensureFresh();
  }, [open, ensureFresh]);

  useEffect(() => {
    if (taskId === null || keys.length === 0) {
      setFound(null);
      return;
    }
    let stale = false;
    const land = (mentions: readonly SessionMention[]) => {
      if (!stale) setFound({ taskId, mentions });
    };
    askByStore(keys, storeId, (asked) => indexMentions(taskId, asked)).then(land, (error: unknown) => {
      log.warn("web:tasks", `asking which sessions name a task failed: ${errorMessage(error)}`);
      land(NONE);
    });
    return () => {
      stale = true;
    };
  }, [taskId, keys, storeId, revision]);

  // The answer of the card before says nothing of this one.
  return found !== null && found.taskId === taskId ? found.mentions : NONE;
}
