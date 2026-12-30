import { isJsonRecord, type PluginStorage, type WorkspaceRef } from "@keepdeck/plugin-api";
import type { DiffMode } from "@keepdeck/ui-kit/DiffView";
import { readGraphWidths, type GraphWidths } from "./graphColumns";
import { readGroupHeights, type GroupHeights } from "./groupHeights";
import { groupKeys, type Group } from "./navigationModel";
import { readTagOrder, type TagOrder } from "./tagOrder";
import { readMessageHeight } from "./messageHeight";

export interface ViewPreferences {
  diffMode: DiffMode;
  wrap: boolean;
  sidebarCollapsed: boolean;
  folded: ReadonlySet<Group>;
  graphWidths: GraphWidths;
  groupHeights: GroupHeights;
  tagOrder: TagOrder;
  messageHeight?: number;
}

export function readPreferences(value: Record<string, unknown> = {}): ViewPreferences {
  const { diffMode, folded } = value;
  return {
    diffMode: diffMode === "inline" || diffMode === "split" || diffMode === "file" ? diffMode : "hunks",
    wrap: value.wrap !== false,
    sidebarCollapsed: value.sidebarCollapsed === true,
    folded: new Set(Array.isArray(folded) ? groupKeys.filter(group => folded.includes(group)) : []),
    graphWidths: readGraphWidths(value.graphWidths),
    groupHeights: readGroupHeights(value.groupHeights),
    tagOrder: readTagOrder(value.tagOrder),
    messageHeight: readMessageHeight(value.messageHeight),
  };
}

// A recreated panel must read after the previous panel's last save. Keep
// only pending IO here, never a session, checkout or cache of preferences.
const pending = new WeakMap<PluginStorage, Map<string, Promise<void>>>();

export function bindPreferences(storage: PluginStorage | undefined, { id, instance }: WorkspaceRef,
  publish: (patch: Partial<ViewPreferences>) => void) {
  const key = JSON.stringify([id, instance]);
  let local: Partial<ViewPreferences> = {};
  let notify: typeof publish | undefined = publish;
  let queued = false;

  function enqueue(run: (store: PluginStorage) => Promise<void>) {
    if (!storage) return;
    const jobs = pending.get(storage) ?? new Map<string, Promise<void>>();
    pending.set(storage, jobs);
    const previous = jobs.get(key) ?? Promise.resolve();
    const next = previous.then(() => run(storage)).catch(() => {
      // Storage is optional. The panel still owns its in-memory choices.
    });
    jobs.set(key, next);
    void next.then(() => {
      if (jobs.get(key) === next) jobs.delete(key);
    });
  }

  enqueue(async store => {
    const saved = await store.workspace({ id, instance }).get("view", isJsonRecord);
    local = { ...readPreferences(saved), ...local };
    notify?.(local);
  });

  return {
    change(patch: Partial<ViewPreferences>) {
      if (!notify) return;
      local = { ...local, ...patch };
      if (storage && !queued) {
        queued = true;
        enqueue(async store => {
          queued = false;
          const { folded, messageHeight, ...settings } = { ...readPreferences(), ...local };
          await store.workspace({ id, instance }).set("view", {
            ...settings, folded: [...folded], ...(messageHeight === undefined ? {} : { messageHeight }),
          });
        });
      }
      notify(patch);
    },
    dispose() { notify = undefined; },
  };
}
