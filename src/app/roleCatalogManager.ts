/**
 * The role catalog on the page: the catalog `keepdeck-roles` tells it, held
 * for every reader. The catalog is Rust's — its folder, every rule of it,
 * what the teams were briefed with and the brief they are owed. This owner
 * subscribes, installs each catalog where the domain reads roles
 * (`configureRoleCatalog`), and hands changes and the word that a brief
 * reached someone back. It decides nothing.
 *
 * The page keeps no roles of its own, so everything that reads them waits
 * for the first catalog: `init` resolves once it is in, and the app starts
 * what reads roles only then.
 */
import { configureRoleCatalog } from "../domain/mail";
import { rolesChange, rolesRebriefed, rolesSubscribe } from "../ipc/roles";
import type { Asked } from "../ipc/generated/roles/Asked";
import type { CatalogTold } from "../ipc/generated/roles/CatalogTold";
import type { ChangeForm } from "../ipc/generated/roles/ChangeForm";
import type { RoleCatalog } from "../ipc/generated/roles/RoleCatalog";
import { log } from "../ipc/log";
import { errorMessage } from "@keepdeck/plugin-api";

export interface RoleCatalogPorts {
  subscribe(onCatalog: (told: CatalogTold) => void): Promise<void>;
  change(change: ChangeForm): Promise<Asked>;
  rebriefed(fingerprint: string): Promise<void>;
  /** Where the page kept what the teams were briefed with before Rust kept
   * it — cleared once. */
  forgetOldBaseline(): void;
}

export interface RoleCatalogManager {
  /** Subscribe — once; resolves when the first catalog is in. */
  init(): Promise<void>;
  /** The catalog as last told; null before the first. Stable between
   * changes (the `useSyncExternalStore` contract). */
  get(): RoleCatalog | null;
  subscribe(listener: () => void): () => void;
  /** A change as the person typed it. */
  change(change: ChangeForm): Promise<Asked>;
  /** A brief with the catalog of `fingerprint` reached someone. */
  rebriefed(fingerprint: string): void;
}

export function createRoleCatalogManager(ports: RoleCatalogPorts): RoleCatalogManager {
  let current: CatalogTold | null = null;
  let boot: Promise<void> | null = null;
  const listeners = new Set<() => void>();
  let arrive: () => void = () => {};
  const arrived = new Promise<void>((resolve) => {
    arrive = resolve;
  });

  /** A catalog told, kept unless one numbered higher is held: the channel
   * need not deliver in the order it was handed. */
  function install(told: CatalogTold): void {
    if (current !== null && told.version <= current.version) return;
    configureRoleCatalog(told.catalog.roles);
    current = told;
    arrive();
    for (const listener of [...listeners]) listener();
  }

  return {
    init(): Promise<void> {
      boot ??= (async () => {
        ports.forgetOldBaseline();
        await ports.subscribe(install);
        await arrived;
      })();
      return boot;
    },

    get: () => current?.catalog ?? null,

    subscribe(listener: () => void): () => void {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },

    change: (change) => ports.change(change),

    rebriefed(fingerprint: string): void {
      // A word that did not land leaves the brief owed: it is said again at
      // the next launch, since Rust still owes it.
      ports.rebriefed(fingerprint).catch((e) => log.warn("web:roles", `the brief's word did not reach the catalog: ${errorMessage(e)}`));
    },
  };
}

/** The key the page kept its baseline under, before the catalog moved. */
const OLD_BASELINE_KEY = "keepdeck.roleCatalog.fingerprint";

/** The app's one catalog owner, wired to the real IPC. The named exports
 * are its bound verbs. */
const manager = createRoleCatalogManager({
  subscribe: rolesSubscribe,
  change: rolesChange,
  rebriefed: rolesRebriefed,
  forgetOldBaseline() {
    try {
      globalThis.localStorage?.removeItem(OLD_BASELINE_KEY);
    } catch {
      // A storage that cannot be reached holds nothing to forget.
    }
  },
});

export const initRoleCatalog = (): Promise<void> => manager.init();
export const getRoleCatalog = (): RoleCatalog | null => manager.get();
export const subscribeRoleCatalog = (listener: () => void): (() => void) => manager.subscribe(listener);
export const changeRole = (change: ChangeForm): Promise<Asked> => manager.change(change);
export const roleCatalogRebriefed = (fingerprint: string): void => manager.rebriefed(fingerprint);
