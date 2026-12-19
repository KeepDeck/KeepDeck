import { existsSync, readdirSync, statSync } from "node:fs";
import { join } from "node:path";

/** Every plugins/<name> directory that carries a manifest.json — the
 * pipeline's unit of work. Sorted by directory name so build order (and
 * hence build log order) is stable; index.json's own order is sorted by
 * manifest id separately, since a folder name need not match its id.
 * @param {string} [pluginsRoot]
 * @returns {string[]}
 */
export function findPluginDirs(pluginsRoot = "plugins") {
  if (!existsSync(pluginsRoot)) return [];
  return readdirSync(pluginsRoot)
    .map((name) => join(pluginsRoot, name))
    .filter(
      (dir) => statSync(dir).isDirectory() && existsSync(join(dir, "manifest.json")),
    )
    .sort();
}
