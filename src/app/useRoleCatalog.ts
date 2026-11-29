import { useEffect, useMemo, useState, useSyncExternalStore } from "react";
import type { Asked } from "../ipc/generated/roles/Asked";
import type { ChangeForm } from "../ipc/generated/roles/ChangeForm";
import type { Place } from "../ipc/generated/roles/Place";
import type { Preview } from "../ipc/generated/roles/Preview";
import type { RoleCatalog } from "../ipc/generated/roles/RoleCatalog";
import { log } from "../ipc/log";
import { changeRole, getRoleCatalog, previewRole, subscribeRoleCatalog } from "./roleCatalogManager";
import { errorMessage } from "@keepdeck/plugin-api";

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

/**
 * What a role made under `label` at `place` would come to, as the catalog
 * judges it — asked on every change of either, none while `ask` is null
 * (no role being made). An answer for an ask since changed is never shown:
 * until the current one is answered, there is none.
 */
export function useRolePreview(ask: { label: string; place: Place } | null): Preview | null {
  const [answered, setAnswered] = useState<{ key: string; preview: Preview } | null>(null);
  // The ask by what it asks: the same label at the same place is the same
  // ask, whatever object carries it.
  const label = ask?.label ?? null;
  const placeKey = ask === null ? null : JSON.stringify(ask.place);
  const key = label === null || placeKey === null ? null : `${placeKey}\n${label}`;
  const place = useMemo<Place | null>(() => (placeKey === null ? null : JSON.parse(placeKey)), [placeKey]);
  useEffect(() => {
    if (label === null || place === null || key === null) return;
    let current = true;
    previewRole(label, place)
      .then((preview) => {
        if (current) setAnswered({ key, preview });
      })
      .catch((e) => log.warn("web:roles", `a new role's preview was not answered: ${errorMessage(e)}`));
    return () => {
      current = false;
    };
  }, [label, place, key]);
  return answered !== null && answered.key === key ? answered.preview : null;
}
