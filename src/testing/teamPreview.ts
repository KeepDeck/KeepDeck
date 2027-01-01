import type { Workspace } from "../domain/deck";
import type { ExistingTeamTarget } from "../ipc/generated/lifecycle/ExistingTeamTarget";
import type { LocationUser } from "../ipc/generated/lifecycle/LocationUser";
import type { TeamTargetPreview } from "../ipc/generated/lifecycle/TeamTargetPreview";

/** The lifecycle answer supplied to tests of the two page doors. */
export function teamPreview(ws: Workspace, folderId: string, target: ExistingTeamTarget, users: LocationUser[]): TeamTargetPreview {
  const cwd = target.kind === "main" ? ws.cwd : target.path;
  return {
    kind: "ready", users, requiresShare: users.length > 0,
    checked: {
      request: { workspace: ws.id, instance: ws.instance, team: null, folderId, target },
      previous: null, folder: ws.cwd, resolvedFolder: ws.cwd, folderKey: "1:2", folderIdentity: null,
      directoryKey: null, directoryIdentity: null, cwd, resolved: cwd, git: null,
      binding: cwd === ws.cwd ? { kind: "main", folderId } : { kind: "legacy" },
    },
  };
}
