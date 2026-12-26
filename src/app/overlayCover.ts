/** A resident overlay can remain mounted without covering the deck. Track
 * the plugins currently covering it so a detached view can still drive its
 * own preview while the main window is blocked. */
const covering = new Map<string, Set<string>>();
let snapshot: readonly string[] = [];
const listeners = new Set<() => void>();

function publish(): void {
  snapshot = [...covering.keys()];
  for (const listener of [...listeners]) listener();
}

export function setOverlayCover(pluginId: string, entryId: string, covers: boolean): void {
  const entries = covering.get(pluginId);
  if (covers) {
    if (entries) {
      entries.add(entryId);
    } else {
      covering.set(pluginId, new Set([entryId]));
      publish();
    }
  } else if (entries?.delete(entryId) && !entries.size) {
    clearOverlayCover(pluginId);
  }
}

/** A plugin torn down mid-preview must not leave the deck paused. */
export function clearOverlayCover(pluginId: string): void {
  if (covering.delete(pluginId)) publish();
}

export function overlayOwners(): readonly string[] {
  return snapshot;
}

export function subscribeOverlayCover(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}
