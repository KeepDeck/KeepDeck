import { isJsonRecord, type GitName, type PluginStorage, type WorkspaceRef } from "@keepdeck/plugin-api";
import type { DiffMode } from "@keepdeck/ui-kit/DiffView";
import { readGraphWidths, type GraphWidths } from "./graphColumns";
import { readGroupHeights, type GroupHeights } from "./groupHeights";
import { groupKeys, type Group } from "./navigationModel";
import { readTagOrder, type TagOrder } from "./tagOrder";
import { readMessageHeight } from "./messageHeight";
import { readSyncSettings, withSync, type SyncSettings } from "./syncModel";

export interface ViewPreferences {
  diffMode: DiffMode;
  wrap: boolean;
  sidebarCollapsed: boolean;
  folded: ReadonlySet<Group>;
  graphWidths: GraphWidths;
  groupHeights: GroupHeights;
  tagOrder: TagOrder;
  branchBases: ReadonlyMap<string, GitName | null>;
  syncSettings: SyncSettings;
  messageHeight?: number;
}

// Most recently chosen checkout/branch pairs come last. An explicit Auto
// must also win against a delayed preference read for the same branch.
const maxBases = 32;
export function withBranchBase(previous: ViewPreferences["branchBases"] | undefined, key: string, name: GitName | null) {
  const bases = new Map(previous);
  bases.delete(key);
  bases.set(key, name);
  const oldest = bases.keys().next();
  if (bases.size > maxBases && !oldest.done) bases.delete(oldest.value);
  return bases;
}

function rawName(value: unknown): value is { bytes: number[] } {
  if (!isJsonRecord(value) || !Array.isArray(value.bytes)) return false;
  const bytes: unknown[] = value.bytes;
  return bytes.length > 0 && bytes.length <= 4096 &&
    bytes.every(byte => typeof byte === "number" && Number.isInteger(byte) && byte >= 0 && byte <= 255);
}

function readBases(value: unknown) {
  const bases = new Map<string, GitName | null>();
  if (!Array.isArray(value)) return bases;
  const entries: unknown[] = value;
  for (const pair of entries.slice(-maxBases)) {
    if (!Array.isArray(pair) || pair.length !== 2) continue;
    const parts: unknown[] = pair;
    const [key, name] = parts;
    if (typeof key !== "string" || key.length > 16384) continue;
    if (name === null || (typeof name === "string" && name.length <= 4096 && /^refs\/(heads|remotes)\//.test(name))) {
      bases.set(key, name);
    } else if (rawName(name)) {
      bases.set(key, { bytes: name.bytes });
    }
  }
  return bases;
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
    branchBases: readBases(value.branchBases),
    syncSettings: readSyncSettings(value.syncSettings),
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
    const initial = readPreferences(saved);
    let branchBases = initial.branchBases;
    for (const [key, name] of local.branchBases ?? []) branchBases = withBranchBase(branchBases, key, name);
    let syncSettings = initial.syncSettings;
    for (const [key, value] of local.syncSettings ?? []) syncSettings = withSync(syncSettings, key, value);
    local = { ...initial, ...local, branchBases, syncSettings };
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
          const { folded, messageHeight, branchBases, syncSettings, ...settings } = { ...readPreferences(), ...local };
          await store.workspace({ id, instance }).set("view", {
            ...settings, folded: [...folded], ...(messageHeight === undefined ? {} : { messageHeight }),
            ...(branchBases.size ? { branchBases: [...branchBases] } : {}),
            ...(syncSettings.size ? { syncSettings: [...syncSettings] } : {}),
          });
        });
      }
      notify(patch);
    },
    dispose() { notify = undefined; },
  };
}
