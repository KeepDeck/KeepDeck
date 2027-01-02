import { invoke } from "@tauri-apps/api/core";

/**
 * Plugins' private per-project directories, made natively
 * (`plugin_projects.rs`) and taken back by the lifecycle. The ids are the
 * host's — the registry's plugin id and the deck's project id — never a
 * plugin's words.
 */

export function pluginProjectDir(pluginId: string, projectId: string): Promise<string> {
  return invoke<string>("plugin_project_dir", { pluginId, projectId });
}
