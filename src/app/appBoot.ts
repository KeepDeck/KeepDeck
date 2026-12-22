/**
 * How the app is made — the one rule of its boot, which the app's own entry
 * (`main.tsx`) and the host's page both go through.
 *
 * The page keeps no roles of its own: the catalog is Rust's, and everything
 * that reads roles — the deck's commands among them, described as they are
 * made — reads it. So the runtime is made only once the first catalog is
 * in. One always comes: the catalog's first read is bounded, and a catalog
 * that stopped is told as one. What does not come is a catalog that could
 * not be subscribed at all; then there is no app to make, and the boot says
 * so rather than starting one whose readers of roles would throw.
 */
import { initRoleCatalog } from "./roleCatalogManager";
import { initUsageHistory } from "./usageHistoryManager";
import type { UsageManager } from "./usageManager";
import { initUsagePersistence } from "./usagePersistence";

/** The app as its boot made it. */
export interface Booted<R> {
  runtime: R;
  /** Stop saving the limits as they change: the page is going. */
  stopSavingLimits(): void;
}

/**
 * Make the runtime, and load what earlier launches kept of the usage.
 *
 * The usage history is asked for at once, beside the catalog: nothing of it
 * waits on the runtime. The last known limits go into the runtime's store
 * before anyone starts it, so the bar starts full (honestly aged) instead of
 * blank until each CLI speaks — the freshest wins either way, but there is no
 * reason to let a live report race a store not yet filled.
 */
export async function bootRuntime<R extends { usageManager: UsageManager }>(make: () => R): Promise<Booted<R>> {
  void initUsageHistory();
  await initRoleCatalog();
  const runtime = make();
  return { runtime, stopSavingLimits: initUsagePersistence(runtime.usageManager) };
}
