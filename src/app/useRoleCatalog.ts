import { useEffect, useRef, useState, useSyncExternalStore } from "react";
import type { Asked } from "../ipc/generated/roles/Asked";
import type { Capability } from "../ipc/generated/roles/Capability";
import type { ChangeForm } from "../ipc/generated/roles/ChangeForm";
import type { DraftInstructions } from "../ipc/generated/roles/DraftInstructions";
import type { Place } from "../ipc/generated/roles/Place";
import type { Preview } from "../ipc/generated/roles/Preview";
import type { RoleCatalog } from "../ipc/generated/roles/RoleCatalog";
import { log } from "../ipc/log";
import { rolesInstructions } from "../ipc/roles";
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
 * The last answer to `ask`, run whenever its `key` — what it asks —
 * changes; nothing is asked while it is null. An answer to an ask since
 * changed is dropped, and an ask that failed leaves none.
 */
function useAnswer<T>(ask: { key: string; run: () => Promise<T> } | null, what: string): { key: string; answer: T } | null {
  const [answered, setAnswered] = useState<{ key: string; answer: T } | null>(null);
  const latest = useRef(ask);
  latest.current = ask;
  const key = ask === null ? null : ask.key;
  useEffect(() => {
    const asked = latest.current;
    if (asked === null || key === null) return;
    let current = true;
    asked
      .run()
      .then((answer) => {
        if (current) setAnswered({ key, answer });
      })
      .catch((e) => {
        log.warn("web:roles", `${what} was not answered: ${errorMessage(e)}`);
        if (current) setAnswered(null);
      });
    return () => {
      current = false;
    };
  }, [key, what]);
  return answered;
}

/**
 * What a role made under `label` at `place` would come to, as the catalog
 * judges it — asked on every change of either, none while `ask` is null
 * (no role being made). An answer for an ask since changed is never shown:
 * until the current one is answered, there is none.
 */
export function useRolePreview(ask: { label: string; place: Place } | null): Preview | null {
  // The ask by what it asks: the same label at the same place is the same
  // ask, whatever object carries it.
  const asked = ask && { key: `${JSON.stringify(ask.place)}\n${ask.label}`, run: () => previewRole(ask.label, ask.place) };
  const answered = useAnswer(asked, "a new role's preview");
  return answered !== null && answered.key === asked?.key ? answered.answer : null;
}

/**
 * What the holder of the role being typed would be told, were it saved so.
 * The answer before stays while the next is on its way — it differs by what
 * was typed since, and a text that vanished at every key could not be read
 * — so a view of another role is another mount of this.
 */
export function useDraftInstructions(core: string, details: string, grants: readonly Capability[]): DraftInstructions | null {
  const asked = { key: JSON.stringify([core, details, grants]), run: () => rolesInstructions(core, details, grants) };
  return useAnswer(asked, "a draft's instructions")?.answer ?? null;
}
