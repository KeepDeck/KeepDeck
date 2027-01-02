/**
 * Putting a project away, as the person asks for it: a confirm first —
 * always, by the person's decision — then the orchestrator's archive.
 *
 * The confirm opens once the lifecycle machine has said what the archive
 * would stop (`lifecycle_preview`), as Close does; an archive the machine
 * would not take now is said at once, with no confirm. The confirm is a
 * TRANSACTION, like Close: it holds the keyboard and sits over every dialog.
 * What it says is `archiveConfirmView`'s, read live, so a project archived
 * or closed elsewhere while the confirm stands takes the confirm down with it
 * instead of asking about something no longer there.
 */
import { useRef, useState } from "react";
import { findProject, findProjectByRef, type Project } from "../domain/deck";
import type { ProjectRef } from "../domain/projectInstance";
import type { Intent } from "../ipc/generated/lifecycle/Intent";
import type { Preview } from "../ipc/generated/lifecycle/Preview";
import { ARCHIVE_WORDS, archiveConfirmView, archiveRefusalText, type ArchiveConfirmView } from "../presentation/archiveView";
import type { AgentOrchestrator } from "./agentOrchestrator";

export interface ArchiveFlow {
  /** The confirm standing, or null. */
  confirming: ArchiveConfirmView | null;
  request(projectId: string): void;
  confirm(): void;
  cancel(): void;
}

export function useArchiveFlow(deps: {
  projects: Project[];
  /** What the machine would do with an archive: the agents it stops, or why
   * it would refuse it now. */
  preview(intent: Intent): Promise<Preview>;
  archive: AgentOrchestrator["archive"];
  onRefused(title: string, message: string): void;
}): ArchiveFlow {
  const [asked, setAsked] = useState<{ ref: ProjectRef; stopping: number } | null>(null);
  // The ask whose preview may still open the confirm: a later request, a
  // cancel or a confirm makes any answer still out a stale one.
  const latest = useRef(0);
  const target = asked ? findProjectByRef(deps.projects, asked.ref) : undefined;
  const live = asked && target && !target.archived ? target : null;
  const settle = () => {
    latest.current += 1;
    setAsked(null);
  };
  return {
    confirming: live && asked ? archiveConfirmView(live, asked.stopping) : null,
    request(projectId) {
      const project = findProject(deps.projects, projectId);
      if (!project || project.archived) return;
      settle();
      const ask = latest.current;
      const ref = { id: project.id, instance: project.instance };
      const { name } = project;
      void deps.preview({ kind: "archive", project: project.id }).then((preview) => {
        if (ask !== latest.current) return;
        if (preview.refusal) {
          const refusal = archiveRefusalText({ kind: "refused", refusal: preview.refusal }, name);
          if (refusal) deps.onRefused(ARCHIVE_WORDS.refusedTitle, refusal);
          return;
        }
        setAsked({ ref, stopping: preview.stops.length });
      });
    },
    confirm() {
      settle();
      if (!live) return;
      const { name } = live;
      void deps.archive({ id: live.id, instance: live.instance }).then((outcome) => {
        const refusal = archiveRefusalText(outcome, name);
        if (refusal) deps.onRefused(ARCHIVE_WORDS.refusedTitle, refusal);
      });
    },
    cancel: settle,
  };
}
