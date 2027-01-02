import { isJsonRecord, type PluginKV, type ProjectRef } from "@keepdeck/plugin-api";
import type { Project } from "../domain/deck";
import { projectInstanceOf, type ProjectInstance } from "../domain/projectInstance";

/**
 * The deck-backed project KV behind `ctx.storage.project(project)`. A
 * plugin's whole slot (`project.plugins[pluginId]`) is one flat object; each KV
 * key is a property of it. Writes go through the deck reducer (the
 * `setProjectPluginSlot` action), so persistence, save debouncing and
 * project deletion all come for free with the deck document.
 *
 * Access to the live deck arrives through a late-bound accessor pair rather
 * than a captured state object: the deck lives in React (`useDeck`), and the
 * runtime's plugin deck bridge keeps the accessor pointed at the
 * CURRENT render's state.
 */
export interface DeckAccess {
  projects(): Project[];
  setPluginSlot(
    projectId: string,
    projectInstance: ProjectInstance,
    pluginId: string,
    value: unknown,
  ): void;
}

export function makeProjectKv(
  access: DeckAccess,
  pluginId: string,
  ref: ProjectRef,
): PluginKV {
  // A handle belongs to the exact lifetime named by the plugin-facing ref. A
  // stale or invented ref stays inert and can never attach itself to a future
  // project that happens to reuse the same public id.
  const projectId = ref.id;
  const projectInstance = projectInstanceOf(ref.instance);
  const project = (): Project | undefined =>
    access
      .projects()
      .find(
        (candidate) =>
          candidate.id === projectId && candidate.instance === projectInstance,
      );
  const slot = (): Record<string, unknown> => {
    const value = project()?.plugins?.[pluginId];
    return isJsonRecord(value) ? value : {};
  };
  return {
    async get<T>(
      key: string,
      accepts: (value: unknown) => value is T,
    ): Promise<T | undefined> {
      const value = slot()[key];
      return accepts(value) ? value : undefined;
    },
    async set(key: string, value: unknown): Promise<void> {
      if (!project()) return;
      access.setPluginSlot(projectId, projectInstance, pluginId, {
        ...slot(),
        [key]: value,
      });
    },
    async delete(key: string): Promise<void> {
      if (!project()) return;
      const { [key]: _gone, ...rest } = slot();
      // An emptied slot is deleted outright (`undefined`), keeping the
      // persisted document sparse — the reducer drops the empty bag.
      access.setPluginSlot(
        projectId,
        projectInstance,
        pluginId,
        Object.keys(rest).length > 0 ? rest : undefined,
      );
    },
  };
}

/**
 * Global plugin storage is NOT implemented on the built-in tier yet: it needs
 * its own durable file next to deck.json (a Rust command that lands with the
 * external tier's install layout). Reads answer "nothing stored"; writes
 * REJECT loudly — silently dropping a write would be invented durability.
 */
export function makeGlobalKvStub(
  warn: (message: string) => void,
): PluginKV {
  return {
    async get<T>(
      _key: string,
      _accepts: (value: unknown) => value is T,
    ): Promise<T | undefined> {
      return undefined;
    },
    async set(key: string): Promise<void> {
      warn(`global storage is not available yet (set "${key}" rejected)`);
      throw new Error("plugin global storage is not implemented yet");
    },
    async delete(key: string): Promise<void> {
      warn(`global storage is not available yet (delete "${key}" rejected)`);
      throw new Error("plugin global storage is not implemented yet");
    },
  };
}
