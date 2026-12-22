// The app's usage store as something outside the app meets it: a scenario
// keeps it from being written, or waits for what the page is never told. The
// store is the scenario's own, in the home of its host.
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";

const open = (home: string) => new DatabaseSync(join(home, "usage.sqlite"), { timeout: 5_000 });

/** Keep the app from writing to its usage store until the answer is called. */
export function holdUsageStore(home: string): () => void {
  const store = open(home);
  store.exec("BEGIN IMMEDIATE");
  return () => {
    store.exec("ROLLBACK");
    store.close();
  };
}

/** Whether the store holds when `sessionId` was first seen. */
export function keptSight(home: string, sessionId: string): boolean {
  const store = open(home);
  try {
    return store.prepare("SELECT 1 FROM session WHERE session_id = ?").get(sessionId) !== undefined;
  } finally {
    store.close();
  }
}
