import { useSyncExternalStore } from "react";
import type { Asked } from "../ipc/generated/roles/Asked";
import type { ChangeForm } from "../ipc/generated/roles/ChangeForm";
import type { RoleCatalog } from "../ipc/generated/roles/RoleCatalog";
import { changeRole, getRoleCatalog, subscribeRoleCatalog } from "./roleCatalogManager";

/**
 * The role catalog as Rust last told it — a React bridge over the
 * `roleCatalogManager` singleton, the way `useSettings` bridges settings.
 * Null before the first catalog, which the app waits for before it renders.
 * Read-only by design: changes go through `useRoleCatalogWrite`.
 */
export function useRoleCatalog(): RoleCatalog | null {
  return useSyncExternalStore(subscribeRoleCatalog, getRoleCatalog);
}

/** How a view asks a change of the role files. */
export interface RoleCatalogWrite {
  change(change: ChangeForm): Promise<Asked>;
}

const write: RoleCatalogWrite = { change: (change) => changeRole(change) };

/** The role catalog's write port. Stable across renders. */
export function useRoleCatalogWrite(): RoleCatalogWrite {
  return write;
}
