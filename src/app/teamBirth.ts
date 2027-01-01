import type { AgentLocation } from "../domain/agents";
import { teamNameTaken, type Workspace } from "../domain/deck";
import type { WorkspaceRef } from "../domain/workspaceInstance";
import type { ExistingTeamTarget } from "../ipc/generated/lifecycle/ExistingTeamTarget";
import type { Site } from "../ipc/generated/lifecycle/Site";
import type { TeamTargetPreview } from "../ipc/generated/lifecycle/TeamTargetPreview";

export type PreviewTarget = (ws: WorkspaceRef, folderId: string, target: ExistingTeamTarget) => Promise<TeamTargetPreview>;

type Birth =
  | { kind: "taken"; name: string }
  | Exclude<TeamTargetPreview, { kind: "ready" }>
  | { kind: "ready"; site: Extract<Site, { kind: "new" | "checked" }> };

/** What the lifecycle is asked for a new team at the place picked in the
 * form. A folder in use comes back with the preview that was shown, which
 * the consent is then given for. */
export async function teamBirth(ws: Workspace, name: string, location: AgentLocation, preview: PreviewTarget): Promise<Birth> {
  const asked = name.trim();
  if (asked && teamNameTaken(ws, asked)) return { kind: "taken", name: asked };
  if (location.kind === "new") {
    const { path, branch, baseBranch, source } = location;
    return { kind: "ready", site: { kind: "new", place: { path, branch }, base: baseBranch ?? null, source } };
  }
  const target: ExistingTeamTarget = location.kind === "main" ? { kind: "main" } : { kind: "linked", path: location.path };
  const result = await preview(ws, location.folderId, target);
  if (result.kind !== "ready") return result;
  return { kind: "ready", site: { kind: "checked", checked: result.checked, users: result.users, share: false } };
}
