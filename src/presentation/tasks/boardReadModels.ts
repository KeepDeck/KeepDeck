import type { TaskBoard } from "../../domain/tasks";
import type { Store } from "../../ipc/generated/tasks/Store";
import type { StoreStatus } from "../../ipc/generated/tasks/StoreStatus";

/** A board as the surface reads it while the application loads and saves. */
export type BoardState =
  | { kind: "loading" }
  | {
      kind: "ready";
      board: TaskBoard;
      /** Why the board on disk lags the one here — the last write's
       * failure, verbatim — or null while disk and memory agree. The
       * board retries on its own; this is how a surface says so. */
      unsaved: string | null;
    }
  /** The file did not decode; its words, verbatim. Read-only until fixed. */
  | { kind: "unreadable"; error: string };

/** A database the person recovers: damaged, or gone though earlier data
 * of it is still there — with the backups that pass the check, newest
 * first (ms since the epoch). */
export interface Recovery {
  kind: "damaged" | "missing";
  backups: readonly number[];
}

/** Whether the store's facts say it cannot be used, so that what it may
 * be recovered from is worth asking it: damaged, missing, or a newer
 * build's. Not while it has not said yet, nor while the boards are off. */
export function storeUnusable(store: Store | null): boolean {
  return store !== null && (store.kind === "damaged" || store.kind === "missing" || store.kind === "too-new");
}

/** What the person can recover a database from, as the store stands: its
 * backups while it is damaged or missing; null when it is usable — or a
 * newer build's, which is not this one's to replace. */
export function recoveryOf(status: StoreStatus): Recovery | null {
  return status.kind === "damaged" || status.kind === "missing" ? { kind: status.kind, backups: status.backups } : null;
}

/** What takes an unusable database's place: a backup, or — with none to
 * restore — an empty database. */
export type RestoreChoice = { kind: "backup"; at: number } | { kind: "empty" };
