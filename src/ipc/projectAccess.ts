import { invoke } from "@tauri-apps/api/core";
import type { ProjectAccess } from "./generated/filePreview/ProjectAccess";
import type { ProjectAccessEntry } from "./generated/filePreview/ProjectAccessEntry";

export function projectAccess(
  path: string,
  projects: ProjectAccessEntry[],
  document: boolean,
  original?: ProjectAccess,
): Promise<ProjectAccess> {
  return invoke("project_access", { path, projects, document, original: original ?? null });
}
