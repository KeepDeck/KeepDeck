import type { Workspace } from "../domain/deck";
import type { CheckedTeamTarget } from "../ipc/generated/lifecycle/CheckedTeamTarget";
import type { LocationUser } from "../ipc/generated/lifecycle/LocationUser";
import type { TeamTargetHead } from "../ipc/generated/lifecycle/TeamTargetHead";
import type { TeamTargetPreview } from "../ipc/generated/lifecycle/TeamTargetPreview";
import { refusalText } from "./lifecycleWords";

export function unavailableTarget(result: Exclude<TeamTargetPreview, { kind: "ready" }>): string {
  return result.kind === "refused" ? refusalText(result.refusal) : "KeepDeck could not verify who uses this directory. Check the project and try again.";
}

/** `noun`: what the reader calls a workspace. It is a project on screen, and
 * keeps the name of the tools' own argument in an answer to an agent. */
export function directoryUsers(workspaces: readonly Workspace[], users: readonly LocationUser[], noun: "project" | "workspace"): string[] {
  return users.map(({ workspace, team, user }) => {
    const ws = workspaces.find((row) => row.id === workspace);
    const owner = ws?.teams?.find((row) => row.id === team);
    const label = owner ? `team “${owner.name}” (${owner.id})` : team;
    const project = ws ? `${noun} “${ws.name}”` : workspace;
    const conversation = user.kind === "team" ? null : user.conversation;
    const session = conversation ? `${conversation.agent} session ${conversation.session}` : null;
    const pane = user.kind === "pane" ? user.pane : null;
    return [project, label, pane, session, user.path].filter(Boolean).join(" · ");
  });
}

/** The question before a team joins a directory in use, a main folder or a
 * worktree: the directory as it was checked, and everyone found there. */
export function sharedDirectoryAsk({ users, path, head }: { users: readonly string[]; path: string; head: TeamTargetHead | null }) {
  const at = head && (head.kind === "branch" ? `Branch: ${head.name}` : `Commit: ${head.commit}`);
  const shared = head ? `files and the ${head.kind === "branch" ? "branch" : "commit"} checked out here` : "files";
  return {
    title: "Share this directory?",
    message: [
      [path, at].filter(Boolean).join("\n"),
      `Agents will share ${shared}. Already in use by:`,
      users.join("\n"),
    ].join("\n\n"),
    confirmLabel: "Share directory",
    cancelLabel: "Back",
  };
}

export function sharedDirectoryRefusal(checked: CheckedTeamTarget, users: readonly string[], confirmation: string): string {
  const head = checked.git?.head;
  const branch = head?.kind === "branch" ? ` (branch “${head.name}”)` : "";
  const detached = head?.kind === "detached" ? ` (commit ${head.commit})` : "";
  const choice = `“${checked.cwd}”${branch}${detached}`;
  const usage = users.length > 0
    ? `${choice} is already in use. Review who shares the files and any checked-out branch.`
    : `No teams or sessions currently use ${choice}. Review the updated selection.`;
  return [
    `Retry with shared: true and shareConfirmation: "${confirmation}", or choose another directory.`,
    usage,
    ...users,
  ].join("\n");
}

export const sharedDirectoryChanged = "The directory selection changed. Review it and make a new request without the earlier shareConfirmation.";
