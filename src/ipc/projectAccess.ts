import { invoke } from "@tauri-apps/api/core";
import type { ProjectAccess } from "./generated/filePreview/ProjectAccess";
import type { ProjectWorkspace } from "./generated/filePreview/ProjectWorkspace";

export function projectAccess(
  path: string,
  workspaces: ProjectWorkspace[],
  document: boolean,
  original?: ProjectAccess,
): Promise<ProjectAccess> {
  return invoke("project_access", { path, workspaces, document, original: original ?? null });
}
