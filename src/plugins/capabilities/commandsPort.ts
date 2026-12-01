import {
  commandsCover,
  type PluginLogger,
  type PluginManifest,
} from "@keepdeck/plugin-api";
import type { CommandRegistry } from "../../domain/commands";
import type { PluginCommandsPort } from "../host/deps";

/**
 * One plugin's window onto the command registry — the `commands` half of the
 * capability model, mirroring what the gate does for services:
 *
 * - `register` DERIVES the registry id (`<pluginId>.<entryId>`), so a plugin
 *   can only ever contribute under its own namespace, and marks the command
 *   the plugin's: it acts for the person, so it is never offered to an agent
 *   over MCP. The context has already checked the manifest declared the
 *   entry.
 * - `execute` admits the plugin's own namespace unconditionally (registering
 *   implies invoking your own) and everything else only when the manifest's
 *   `commands` capability patterns cover it. A refusal is a RESULT, not a
 *   throw — invokers get one uniform error channel on both tiers, and a
 *   violation still lands in the log.
 */
export function createPluginCommandsPort(
  manifest: PluginManifest,
  registry: CommandRegistry,
  log: PluginLogger,
): PluginCommandsPort {
  const pluginId = manifest.id;

  return {
    register(spec) {
      const off = registry.register({
        id: `${pluginId}.${spec.id}`,
        title: spec.title,
        args: spec.args,
        run: spec.run,
        // Whose it is, said by the one door it came through: a plugin's
        // command acts for the person and is never offered to an agent.
        plugin: pluginId,
      });
      return { dispose: off };
    },
    async execute(id, args) {
      if (!id.startsWith(`${pluginId}.`) && !commandsCover(manifest.capabilities, id)) {
        const message = `commands.execute: "${id}" requires a "commands" capability covering it, which the manifest does not declare`;
        log.warn(message);
        return { ok: false, error: { code: "not-permitted", message } };
      }
      return registry.execute(id, args, { kind: "plugin", pluginId });
    },
    async list() {
      return registry.list();
    },
  };
}
