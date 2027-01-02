import type { AgentLocation } from "../presentation/agentDialog";
import { teamNameTaken, type Project } from "../domain/deck";
import type { ProjectRef } from "../domain/projectInstance";
import type { ExistingTeamTarget } from "../ipc/generated/lifecycle/ExistingTeamTarget";
import type { Site } from "../ipc/generated/lifecycle/Site";
import type { TeamTargetPreview } from "../ipc/generated/lifecycle/TeamTargetPreview";

export type PreviewTarget = (project: ProjectRef, folderId: string, target: ExistingTeamTarget, team?: string) => Promise<TeamTargetPreview>;

export type TeamSite = Extract<Site, { kind: "new" | "checked" }>;

type PlaceSite = Exclude<TeamTargetPreview, { kind: "ready" }> | { kind: "ready"; site: TeamSite };

type Birth = { kind: "taken"; name: string } | PlaceSite;

/** What the lifecycle is asked for a new team at the place picked in the
 * form. */
export async function teamBirth(project: Project, name: string, location: AgentLocation, preview: PreviewTarget): Promise<Birth> {
  const asked = name.trim();
  if (asked && teamNameTaken(project, asked)) return { kind: "taken", name: asked };
  return placeSite(project, location, preview);
}

/** The place picked in the form, as the lifecycle takes it: for a new team, or
 * for `team`, which is not a user of its own folder. A folder in use comes
 * back with the preview that was shown, which the consent is then given for. */
export async function placeSite(project: ProjectRef, location: AgentLocation, preview: PreviewTarget, team?: string): Promise<PlaceSite> {
  if (location.kind === "new") {
    const { path, branch, baseBranch, source } = location;
    return { kind: "ready", site: { kind: "new", place: { path, branch }, base: baseBranch ?? null, source } };
  }
  if (location.kind === "checked") {
    return { kind: "ready", site: { kind: "checked", checked: location.checked, users: location.users, share: false } };
  }
  const target: ExistingTeamTarget = location.kind === "main"
    ? { kind: "main" }
    : { kind: "linked", path: location.path, registration: location.registration };
  const result = await preview(project, location.folderId, target, team);
  if (result.kind !== "ready") return result;
  return { kind: "ready", site: { kind: "checked", checked: result.checked, users: result.users, share: false } };
}

/** The lifecycle's word on a folder from the system's dialog. A new team may
 * bring its folder into the project, and the person is told so before the team
 * is made. What the project has already is used as it is there. A standing
 * team (`team`) moves only within the project. */
export async function chosenDirectory(project: ProjectRef, path: string, preview: PreviewTarget, team?: string): Promise<TeamTargetPreview> {
  const within = () => preview(project, "", { kind: "projectPath", path }, team);
  if (team !== undefined) return within();
  const added = await preview(project, "", { kind: "attach", path });
  if (added.kind !== "refused") return added;
  switch (added.refusal.kind) {
    case "duplicateFolder":
      return within();
    case "linkedFolder": {
      const held = await within();
      // A worktree of a repository the project has no folder of.
      return held.kind === "refused" && held.refusal.kind === "folderUnavailable" ? added : held;
    }
    default:
      return added;
  }
}
