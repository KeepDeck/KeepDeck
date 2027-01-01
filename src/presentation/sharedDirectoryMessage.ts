import type { Workspace } from "../domain/deck";
import type { CheckedTeamTarget } from "../ipc/generated/lifecycle/CheckedTeamTarget";
import type { LocationUser } from "../ipc/generated/lifecycle/LocationUser";
import type { TeamTargetPreview } from "../ipc/generated/lifecycle/TeamTargetPreview";
import { refusalText } from "./lifecycleWords";

export function unavailableTarget(result: Exclude<TeamTargetPreview, { kind: "ready" }>): string {
  return result.kind === "refused" ? refusalText(result.refusal) : "KeepDeck could not verify who uses this directory. Check the project and try again.";
}

export function directoryUsers(workspaces: readonly Workspace[], users: readonly LocationUser[]): string[] {
  return users.map(({ workspace, team, user }) => {
    const ws = workspaces.find((row) => row.id === workspace);
    const owner = ws?.teams?.find((row) => row.id === team);
    const label = owner ? `team “${owner.name}” (${owner.id})` : team;
    const project = ws ? `workspace “${ws.name}”` : workspace;
    const conversation = user.kind === "team" ? null : user.conversation;
    const session = conversation ? `${conversation.agent} session ${conversation.session}` : null;
    const pane = user.kind === "pane" ? user.pane : null;
    return [project, label, pane, session, user.path].filter(Boolean).join(" · ");
  });
}

export function sharedDirectoryAsk(users: readonly string[], directory: string) {
  return {
    title: "Share this directory?",
    message: `${directory} is already in use. Agents will share files and any branch checked out here.\n\n${users.join("\n")}`,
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
