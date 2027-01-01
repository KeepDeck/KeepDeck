import type { Workspace } from "../domain/deck";
import type { ExistingTeamTarget } from "../ipc/generated/lifecycle/ExistingTeamTarget";
import type { LocationUser } from "../ipc/generated/lifecycle/LocationUser";
import type { TeamTargetPreview } from "../ipc/generated/lifecycle/TeamTargetPreview";

/** The lifecycle answer supplied to tests of the two page doors. */
export function teamPreview(ws: Workspace, folderId: string, target: ExistingTeamTarget, users: LocationUser[]): TeamTargetPreview {
  const folder = target.kind === "attach" || target.kind === "projectPath" ? target.path : ws.folders.find(({ id }) => id === folderId)?.path;
  if (folder === undefined) return { kind: "refused", refusal: { kind: "workspaceChanged" } };
  const cwd = target.kind === "main" ? folder : target.path;
  return {
    kind: "ready", users, requiresShare: users.length > 0,
    checked: {
      request: { workspace: ws.id, instance: ws.instance, team: null, folderId, target },
      previous: null, folder, resolvedFolder: folder, folderKey: "1:2", folderIdentity: null,
      directoryKey: null, directoryIdentity: null, cwd, resolved: cwd, git: null,
      source: { folderId, ...(cwd !== folder && { registration: { checkout: "1:3", admin: "1:4" } }) },
    },
  };
}
