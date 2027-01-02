import { useLayoutEffect, useRef, useState, type RefObject } from "react";
import type { ProjectFolder, Workspace } from "../../domain/deck";
import type { IntentOutcome } from "../../domain/lifecycle";
import type { WorkspaceRef } from "../../domain/workspaceInstance";
import type { FolderChange } from "../../ipc/generated/lifecycle/FolderChange";
import type { FolderChangePlan } from "../../ipc/generated/lifecycle/FolderChangePlan";
import {
  FOLDER_CHANGE_WORDS,
  folderChangeCompleted,
  folderChangeView,
  type FolderChangeState,
  type FolderChangeView,
} from "../../presentation/projectFolderChangeView";
import { WORKSPACES_WORDS } from "../../presentation/workspacesWindowView";
import { isBehindModalLayer } from "../../ui/inertBackground";

interface FolderChangeRequest {
  project: WorkspaceRef;
  folder: ProjectFolder;
  opener: HTMLButtonElement;
  state: FolderChangeState;
}

export interface ProjectFolderChangeDoors {
  pickFolder(title: string): Promise<string | null>;
  previewFolderChange(project: WorkspaceRef, folder: ProjectFolder, path: string): Promise<FolderChange>;
  onChangeFolder(plan: FolderChangePlan): Promise<IntentOutcome>;
}

export function useProjectFolderChange(
  workspace: Workspace,
  foldersHeading: RefObject<HTMLHeadingElement | null>,
  setNotice: (notice: string | null) => void,
  { pickFolder, previewFolderChange, onChangeFolder }: ProjectFolderChangeDoors,
) {
  const [request, setRequest] = useState<FolderChangeRequest | null>(null);
  // Claim the action synchronously, including clicks batched before React renders.
  const active = useRef<FolderChangeRequest | null>(null);
  const pickerOpen = useRef(false);
  const focusBack = useRef<HTMLButtonElement | null>(null);
  const view = request && folderChangeView(workspace, request.folder, request.state);

  useLayoutEffect(() => () => { active.current = null; }, []);

  function show(next: FolderChangeRequest | null) {
    active.current = next;
    setRequest(next);
  }

  function close(opener: HTMLButtonElement) {
    focusBack.current = opener;
    show(null);
  }

  useLayoutEffect(() => {
    // The folder list mounts a new row when a binding changes, even when
    // a new folder ID has the same path. A submitted write may replace its
    // own opener while its outcome is still in flight.
    if (request && active.current === request && request.state.kind !== "saving" && !request.opener.isConnected) {
      close(request.opener);
    }
    if (!request && focusBack.current) {
      const opener = focusBack.current;
      focusBack.current = null;
      const target = opener.isConnected ? opener : foldersHeading.current;
      if (!isBehindModalLayer(target)) target?.focus({ preventScroll: true });
    }
  });

  function owns(expected: FolderChangeRequest) {
    return active.current === expected && expected.opener.isConnected;
  }

  async function pick(
    target: Omit<FolderChangeRequest, "state">,
    selected: string | null,
    previous?: { state: FolderChangeState; asked: FolderChangeView },
  ) {
    const picking: FolderChangeRequest = { ...target, state: { kind: "picking", selected, asked: previous?.asked } };
    pickerOpen.current = true;
    show(picking);
    let path: string | null;
    try {
      path = await pickFolder(WORKSPACES_WORDS.chooseFolder);
    } catch {
      if (owns(picking)) show({ ...picking, state: { kind: "pickerFailed", selected } });
      return;
    } finally {
      pickerOpen.current = false;
    }
    if (!owns(picking)) return;
    if (path === null) {
      if (previous && previous.state.kind !== "checking") show({ ...picking, state: previous.state });
      else close(picking.opener);
      return;
    }
    const checking: FolderChangeRequest = { ...picking, state: { kind: "checking", selected: path } };
    show(checking);
    try {
      const answer = await previewFolderChange(checking.project, checking.folder, path);
      if (!owns(checking)) return;
      if (answer.kind === "same") {
        setNotice(FOLDER_CHANGE_WORDS.unchanged);
        close(checking.opener);
      } else {
        show({ ...checking, state: { kind: "checked", selected: path, answer } });
      }
    } catch {
      if (owns(checking)) show({ ...checking, state: { kind: "checkFailed", selected: path } });
    }
  }

  async function confirm(expected: FolderChangeRequest, plan: FolderChangePlan, asked: FolderChangeView) {
    if (!owns(expected)) return;
    const saving: FolderChangeRequest = { ...expected, state: { kind: "saving", plan, asked } };
    show(saving);
    let outcome: IntentOutcome | null;
    try {
      outcome = await onChangeFolder(plan);
    } catch {
      outcome = null;
    }
    if (active.current !== saving) return;
    if (outcome?.kind === "accepted") {
      setNotice(folderChangeCompleted(plan));
      close(saving.opener);
    } else {
      show({ ...saving, state: { kind: "saveFailed", plan, outcome } });
    }
  }

  return {
    view,
    open(row: ProjectFolder, opener: HTMLButtonElement) {
      if (active.current || pickerOpen.current || !opener.isConnected) return;
      const folder = workspace.folders.find(({ id, path }) => id === row.id && path === row.path);
      if (!folder) return;
      setNotice(null);
      void pick({
        project: { id: workspace.id, instance: workspace.instance },
        folder,
        opener,
      }, null);
    },
    choose() {
      if (!request || !view?.choose || view.waiting || pickerOpen.current || !owns(request)) return;
      void pick(request, view.selected, { state: request.state, asked: view });
    },
    dismiss() {
      if (request && view?.cancel && owns(request)) close(request.opener);
    },
    confirm() {
      if (request && view?.confirm && !view.waiting) void confirm(request, view.confirm.plan, view);
    },
  };
}
