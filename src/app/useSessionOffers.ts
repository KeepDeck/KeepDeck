import { useCallback, useEffect, useMemo, useState } from "react";
import type { ResumeBlock } from "../presentation/sessionResumeView";
import { rowKeyOf, type SessionHandle, type SessionRecord } from "../domain/journal";
import type { WorkspaceRef } from "../domain/workspaceInstance";
import type { ResumeCandidate } from "../ipc/generated/lifecycle/ResumeCandidate";
import type { ResumeIssue } from "../ipc/generated/lifecycle/ResumeIssue";
import { resumeOffers } from "../ipc/lifecycle";
import { recordedStart } from "./lifecycle/recordedStart";

export interface ResumeTeam {
  workspace: WorkspaceRef;
  teamId: string;
  cwd: string | null;
}

type Row = { handle: SessionHandle };
type Observations = Pick<ResumeCandidate, "claimed"> &
  Pick<ResumeCandidate["read"], "supportsResume" | "busyOutside" | "dirPresent">;
export type ResumeLookup<T> = (row: T) => ResumeBlock;

/** A batch answers only the rows it read. The open transcript or pick may
 * have left the page, or have the same key as a newer hit in another folder. */
export function useSessionOffers<T extends Row>(
  team: ResumeTeam | null,
  records: readonly SessionRecord[] | undefined,
  rows: readonly T[],
  selected: T | null,
  facts: (row: T) => Observations,
): ResumeLookup<T> {
  const workspace = team?.workspace.id;
  const instance = team?.workspace.instance;
  const teamId = team?.teamId;
  const cwd = team?.cwd;
  const bindings = useMemo(() => {
    const byKey = new Map<string, ResumeCandidate["read"]["records"]>();
    for (const record of records ?? []) {
      const key = rowKeyOf(record);
      const group = byKey.get(key) ?? [];
      group.push(recordedStart(record));
      byKey.set(key, group);
    }
    return byKey;
  }, [records]);
  const extra = useMemo(() => selected && !rows.includes(selected) ? selected : null, [rows, selected]);
  const request = useMemo(() => {
    if (workspace === undefined || instance === undefined || teamId === undefined || cwd == null) return null;
    const listed = extra ? [...rows, extra] : rows;
    const candidates = listed.map((row): ResumeCandidate => {
      const { handle } = row;
      const { claimed, ...observations } = facts(row);
      return {
        source: { agent: handle.agent, session: handle.sessionId },
        claimed,
        read: { workspace, instance, cwd: handle.cwd, records: bindings.get(rowKeyOf(handle)) ?? [], ...observations },
      };
    });
    return { workspace, teamId, listed, candidates };
  }, [workspace, instance, teamId, cwd, rows, extra, facts, bindings]);

  const [answer, setAnswer] = useState<{ request: typeof request; issues: Map<T, ResumeIssue | null> }>();
  useEffect(() => {
    if (!request?.listed.length) return;
    let active = true;
    const receive = (results: (ResumeIssue | null)[]) => {
      if (!active) return;
      const issues = new Map<T, ResumeIssue | null>();
      results.forEach((issue, i) => issues.set(request.listed[i], issue));
      setAnswer({ request, issues });
    };
    void resumeOffers(request.workspace, request.teamId, request.candidates).then(receive, () => receive([]));
    return () => { active = false; };
  }, [request]);

  return useCallback((row: T): ResumeBlock => {
    if (!request) return "unavailable";
    if (answer?.request !== request) return "checking";
    const issue = answer.issues.get(row);
    return issue === undefined ? "unavailable" : issue;
  }, [request, answer]);
}
