/**
 * The plugins' owner for the lifecycle machine's commands: the terminals
 * the plugins keep for their own processes. A project the machine forgets
 * lets go of every one a plugin kept in it, once their sessions are over —
 * and says whether there was any. Asked again, it finds none.
 */
import { ownerRefused, type CommandOwner } from "../lifecycleSnapshot";

export interface PluginTerminalsPort {
  /** Let go of every terminal a plugin kept in `project`: whether any
   * was kept. */
  releaseProject(project: string): Promise<boolean>;
}

export function createPluginsOwner(terminals: PluginTerminalsPort): CommandOwner {
  return {
    async carry({ cmd }) {
      if (cmd.kind !== "releasePlugins") return ownerRefused({ kind: "wrongOwner", command: cmd.kind });
      const kept = await terminals.releaseProject(cmd.project);
      return { kind: kept ? "applied" : "unchanged", revision: null };
    },
  };
}
