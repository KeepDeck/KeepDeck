/**
 * The question asked before a folder leaves its project, and the one about
 * its saved sessions: read what uses it, then ask the lifecycle to detach it.
 * [`folderDialogView`] says what each step shows.
 */
import { useRef, useState } from "react";
import type { ProjectFolder, Workspace } from "../../domain/deck";
import type { IntentOutcome } from "../../domain/lifecycle";
import type { WorkspaceRef } from "../../domain/workspaceInstance";
import type { FolderUsage } from "../../ipc/generated/lifecycle/FolderUsage";
import {
  folderDialogView,
  type FolderCheckState,
  type FolderDialogState,
} from "../../presentation/workspacesWindowView";

export interface FolderInquiryDoors {
  folderUsage(workspace: WorkspaceRef, folderId: string): Promise<FolderUsage>;
  onDetachFolder(workspace: WorkspaceRef, folderId: string): Promise<IntentOutcome>;
}

/** A folder with the worktrees listed for it, which stay on disk. */
export type InquiredFolder = ProjectFolder & { worktrees: readonly string[] };

type FolderInquiry = {
  project: WorkspaceRef;
  folder: InquiredFolder;
  opener: HTMLButtonElement;
} & FolderDialogState;

/** The project asked about, with the doors to the lifecycle. Null where there
 * is nothing to ask: nothing is then opened. */
export type FolderInquirySource = (FolderInquiryDoors & { workspace: Workspace }) | null;

export function useFolderInquiry(
  source: FolderInquirySource,
  on: {
    /** The folder left the project; the dialog is closed. */
    removed(folder: InquiredFolder): void;
    /** The person closed the dialog without a removal. */
    dismissed(opener: HTMLButtonElement): void;
  },
) {
  const [inquiry, setInquiry] = useState<FolderInquiry | null>(null);
  const submitted = useRef<FolderInquiry | null>(null);
  const view = inquiry && source && folderDialogView(source.workspace, inquiry.folder, inquiry);

  async function check(
    kind: FolderInquiry["kind"],
    folder: InquiredFolder,
    opener: HTMLButtonElement,
    previous?: Extract<FolderCheckState, { kind: "checking" }>["previous"],
  ) {
    if (!source) return;
    const project = { id: source.workspace.id, instance: source.workspace.instance };
    const request: FolderInquiry = { kind, project, folder, opener, state: { kind: "checking", previous } };
    setInquiry(request);
    let state: FolderCheckState;
    try {
      state = { kind: "checked", usage: await source.folderUsage(project, folder.id) };
    } catch {
      state = { kind: "checkFailed" };
    }
    setInquiry((current) => current === request ? { ...request, state } : current);
  }

  function close() {
    submitted.current = null;
    setInquiry(null);
  }

  async function confirm() {
    if (!source || inquiry?.kind !== "remove" || !view?.confirm || view.busy || submitted.current === inquiry) return;
    submitted.current = inquiry;
    const { project, folder } = inquiry;
    setInquiry({ ...inquiry, state: { kind: "removing", folders: source.workspace.folders.length } });
    try {
      const outcome = await source.onDetachFolder(project, folder.id);
      if (outcome.kind === "accepted") {
        close();
        on.removed(folder);
      } else {
        setInquiry({ ...inquiry, state: { kind: "refused", outcome } });
      }
    } catch {
      setInquiry({ ...inquiry, state: { kind: "removeFailed" } });
    }
  }

  return {
    /** A question stands over the surface that asked. */
    open: inquiry !== null,
    check: (kind: FolderInquiry["kind"], folder: InquiredFolder, opener: HTMLButtonElement) =>
      void check(kind, folder, opener),
    close,
    dialog: inquiry && view ? {
      kind: inquiry.kind,
      path: inquiry.folder.path,
      view,
      onDismiss: () => {
        if (view.busy || submitted.current === inquiry) return;
        close();
        on.dismissed(inquiry.opener);
      },
      onRetry: () => {
        const { state } = inquiry;
        if (state.kind === "checking" || state.kind === "removing") return;
        void check(inquiry.kind, inquiry.folder, inquiry.opener, state);
      },
      removal: inquiry.kind === "remove"
        ? { worktrees: inquiry.folder.worktrees, onConfirm: () => void confirm() }
        : undefined,
    } : null,
  };
}
