import { findTeam, type ProjectFolder, type Workspace } from "../domain/deck";
import type { IntentOutcome } from "../domain/lifecycle";
import type { FolderChange } from "../ipc/generated/lifecycle/FolderChange";
import type { FolderChangeAction } from "../ipc/generated/lifecycle/FolderChangeAction";
import type { FolderChangePlan } from "../ipc/generated/lifecycle/FolderChangePlan";
import { intentOutcomeText, refusalText } from "./lifecycleWords";
import { folderUsageRow, folderUsageRows } from "./workspacesWindowView";

type Preview = Exclude<FolderChange, { kind: "same" }>;

export type FolderChangeState =
  /** `asked` is what the dialog showed when the picker or the save began: it
   * stays until the answer. */
  | { kind: "picking"; selected: string | null; asked?: FolderChangeView }
  | { kind: "pickerFailed"; selected: string | null }
  | { kind: "checking" | "checkFailed"; selected: string }
  | { kind: "checked"; selected: string; answer: Preview }
  | { kind: "saving"; plan: FolderChangePlan; asked: FolderChangeView }
  | { kind: "saveFailed"; plan: FolderChangePlan; outcome: Exclude<IntentOutcome, { kind: "accepted" }> | null };

export const FOLDER_CHANGE_WORDS = {
  current: "Current folder",
  selected: "Selected folder",
  users: "Teams and sessions using the current folder",
  cancel: "Cancel",
  saving: "Saving…",
  unchanged: "This folder is already in the project.",
};

const effects = {
  add: {
    title: "Keep both folders?",
    confirm: "Add folder",
    message: "Add the selected folder and keep the current folder for its teams and sessions.",
    worktrees: "Worktrees kept with the current folder",
    success: (path: string) => `Added ${path} to the project.`,
  },
  replace: {
    title: "Replace project folder?",
    confirm: "Replace folder",
    message: "The selected folder takes the current folder’s place in the project. The current folder and its worktrees stay on disk.",
    worktrees: "Worktrees kept on disk",
    success: (path: string) => `Replaced the project folder with ${path}.`,
  },
  relink: {
    title: "Change project folder?",
    confirm: "Change folder",
    message: "KeepDeck found the same folder at a new path. This updates the project link. Running sessions stay open. To resume a saved session, its folder must be available at the original path.",
    worktrees: "Worktrees kept at their current paths",
    success: (path: string) => `Updated the project folder to ${path}.`,
  },
} satisfies Record<FolderChangeAction, {
  title: string;
  confirm: string;
  message: string;
  worktrees: string;
  success(path: string): string;
}>;

export function folderChangeCompleted(plan: FolderChangePlan): string {
  return effects[plan.action].success(plan.selected.path);
}

function planUsers(workspace: Workspace, plan: FolderChangePlan) {
  return plan.users.map((user) => {
    const row = folderUsageRow(workspace, user, true);
    if (plan.action !== "relink" || user.kind !== "team") return row;
    const team = findTeam(workspace, user.team);
    if (team?.location.kind === "attached" && team.source?.folderId === plan.from.id && !team.source.registration) {
      return { ...row, label: "Start folder for new sessions", path: plan.selected.path };
    }
    return { ...row, label: "Working directory stays here" };
  });
}

export interface FolderChangeView {
  title: string;
  current: string;
  selected: string | null;
  message: string;
  alert?: boolean;
  choose: boolean;
  cancel: boolean;
  /** The picker or the save is out: choosing and confirming wait. */
  waiting: boolean;
  saving: boolean;
  /** Said to a screen reader where the shown message stays. */
  progress: string | null;
  confirm?: { label: string; plan: FolderChangePlan };
  users?: ReturnType<typeof folderUsageRows>;
  worktrees?: { title: string; paths: string[] };
}

export function folderChangeView(workspace: Workspace, from: ProjectFolder, state: FolderChangeState): FolderChangeView {
  const base = {
    title: "Change project folder",
    current: from.path,
    selected: "selected" in state ? state.selected : state.plan.selected.path,
    choose: true,
    cancel: true,
    waiting: false,
    saving: false,
    progress: null,
  };
  switch (state.kind) {
    case "picking": {
      const message = "Waiting for the folder picker…";
      return state.asked ? { ...state.asked, waiting: true, progress: message } : { ...base, message, waiting: true };
    }
    case "pickerFailed":
      return { ...base, message: "Could not open the folder picker. Try again.", alert: true };
    case "checking":
      return { ...base, message: "Checking the selected folder…" };
    case "checkFailed":
      return { ...base, message: "Could not check the selected folder. Choose a folder to try again.", alert: true };
    case "saving":
      return { ...state.asked, waiting: true, saving: true, cancel: false, progress: "Waiting for the project to be saved…" };
    case "saveFailed":
      return {
        ...base,
        message: (state.outcome && intentOutcomeText(state.outcome)) ??
          "Could not confirm the project folder was saved. Check the folder list before choosing again.",
        alert: true,
      };
    case "checked": {
      const { answer } = state;
      if (answer.kind === "refused") return { ...base, message: refusalText(answer.refusal), alert: true };
      if (answer.kind === "usageUnknown") {
        return {
          ...base,
          message: "KeepDeck could not verify all working directories and saved session paths for this folder.",
          alert: true,
          users: folderUsageRows(workspace, answer.users, true),
        };
      }
      const { plan } = answer;
      const effect = effects[plan.action];
      const paths = plan.action === "relink" ? plan.linked : plan.previousLinked;
      return {
        ...base,
        selected: plan.selected.path,
        title: effect.title,
        message: effect.message,
        confirm: { label: effect.confirm, plan },
        users: planUsers(workspace, plan),
        worktrees: paths.length ? { title: effect.worktrees, paths } : undefined,
      };
    }
  }
}
