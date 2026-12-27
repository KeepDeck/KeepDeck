import { isJsonRecord } from "@keepdeck/plugin-api";

function registry(): Map<number, unknown> | null {
  const internals: unknown = Reflect.get(globalThis, "__TAURI_INTERNALS__");
  if (!isJsonRecord(internals)) return null;
  return internals.callbacks instanceof Map ? internals.callbacks : null;
}

/** The patched ESM API registers a persistent handler by identity. The
 * injected runtime can still allocate a reply over it (large channel reads
 * bypass the ESM API). Tauri keeps the subscription and its original key.
 * Repair only a vacant slot, never a reply still in flight. */
export function watchIpcCallback(handler: unknown, restored: () => void): () => void {
  const callbacks = registry();
  if (callbacks) {
    for (const [id, callback] of callbacks) {
      if (callback !== handler) continue;
      const timer = setInterval(() => {
        if (callbacks.has(id)) return;
        callbacks.set(id, callback);
        restored();
      }, 10_000);
      return () => clearInterval(timer);
    }
  }
  return () => {};
}

/** How many invoke callbacks the Tauri IPC glue still holds.
 *
 * Every `invoke` registers two one-shot callbacks (resolve and reject) in the
 * glue's `callbacks` map and removes both when its answer arrives
 * (`tauri/scripts/core.js`). A call whose answer never comes leaves both
 * behind for good, together with its promise and closures. The map is exposed
 * by Tauri for debugging; reading its size is the one way to tell, from
 * inside the page, whether unanswered calls are piling up.
 *
 * `null` when there is no Tauri glue to ask (tests, plain vite) — an absent
 * answer, never a zero that would read as "nothing pending". */
export function pendingIpcCallbacks(): number | null {
  return registry()?.size ?? null;
}
