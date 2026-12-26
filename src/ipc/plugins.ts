import { invoke } from "@tauri-apps/api/core";
import { API_VERSION, MIN_COMPATIBLE_API_VERSION } from "@keepdeck/plugin-api";

/** The native scan picks a single source per id. The generation binds the
 * raw manifest to all of its documents, modules and resources. */
export interface InstalledPluginRecord {
  dirName: string;
  manifestJson: string;
  source: "archive" | "dev";
  generation: string;
}

export function scanPlugins(builtinIds: string[], onlyId?: string): Promise<InstalledPluginRecord[]> {
  return invoke<InstalledPluginRecord[]>("plugins_scan", {
    builtinIds, onlyId,
    minApiVersion: MIN_COMPATIBLE_API_VERSION,
    apiVersion: API_VERSION,
  });
}
