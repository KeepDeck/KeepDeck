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
import { connectDeck, type DeckPage } from "../ipc/state";
import { initRoleCatalog } from "./roleCatalogManager";
import { usageLedger } from "./usageFeed";

/** Make the runtime. The usage ledger is heard at once, beside the catalog:
 * nothing of it waits on the runtime. */
export async function bootRuntime<R>(make: (page: DeckPage) => R): Promise<R> {
  void usageLedger.init();
  const [page] = await Promise.all([connectDeck(), initRoleCatalog()]);
  return make(page);
}
