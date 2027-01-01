import type { Workspace } from "../domain/deck";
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

export function sharedDirectoryRefusal(users: readonly string[]): string {
  return `This directory is already in use. Pass shared: true to share it, or name another.\n${users.join("\n")}`;
}
