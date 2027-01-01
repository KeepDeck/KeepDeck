import { normalizePath, teamNameTaken, type Workspace } from "../domain/deck";
import type { Site } from "../domain/lifecycle";
import type { WorkspaceRef } from "../domain/workspaceInstance";
import type { ExistingTeamTarget } from "../ipc/generated/lifecycle/ExistingTeamTarget";
import type { Site as CreationSite } from "../ipc/generated/lifecycle/Site";
import type { TeamTargetPreview } from "../ipc/generated/lifecycle/TeamTargetPreview";

export type PreviewTarget = (ws: WorkspaceRef, folderId: string, target: ExistingTeamTarget) => Promise<TeamTargetPreview>;

type Birth =
  | { kind: "taken"; name: string }
  | Exclude<TeamTargetPreview, { kind: "ready" }>
  | { kind: "ready"; site: Extract<CreationSite, { kind: "new" | "checked" }> };

/** The original doors have no folder picker. Only a sole project folder
 * supplies a selection. Keep the actual preview through the answer. */
export async function teamBirth(ws: Workspace, name: string, site: Site, preview: PreviewTarget): Promise<Birth> {
  const asked = name.trim();
  if (asked && teamNameTaken(ws, asked)) return { kind: "taken", name: asked };
  if (site.kind === "new") return { kind: "ready", site };
  const folders = ws.folders ?? [{ id: "root", path: ws.cwd }];
  if (folders.length !== 1) return { kind: "refused", refusal: { kind: "workspaceChanged" } };
  const result = await preview(ws, folders[0].id, site.kind === "root" ? { kind: "main" } : { kind: "directory", path: normalizePath(site.cwd) });
  if (result.kind !== "ready") return result;
  return { kind: "ready", site: { kind: "checked", checked: result.checked, users: result.users, share: false } };
}
