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
import { rolesChange, rolesCreate, rolesPreview, rolesRebriefed, rolesSubscribe } from "../ipc/roles";
import type { Asked } from "../ipc/generated/roles/Asked";
import type { ChangeForm } from "../ipc/generated/roles/ChangeForm";
import type { CommandAsked } from "../ipc/generated/roles/CommandAsked";
import type { CommandForm } from "../ipc/generated/roles/CommandForm";
import { TOLD_PATIENCE_MS } from "../ipc/generated/roles/patience";
import type { Place } from "../ipc/generated/roles/Place";
import type { Preview } from "../ipc/generated/roles/Preview";
import type { RoleCatalog } from "../ipc/generated/roles/RoleCatalog";
import type { Seat } from "../ipc/generated/roles/Seat";
import type { Asker } from "../ipc/generated/shell/Asker";
import { log } from "../ipc/log";
import { errorMessage } from "@keepdeck/plugin-api";

export interface RoleCatalogPorts {
  subscribe(onCatalog: (catalog: RoleCatalog) => void): Promise<void>;
  change(change: ChangeForm): Promise<Asked>;
  /** A role made as a command's arguments say it, asked by `asker` beside
   * `held`, the seats every pane on the deck holds. */
  create(asker: Asker, held: readonly Seat[], form: CommandForm): Promise<CommandAsked>;
  /** What a role made under `label` at `place` would come to. */
  preview(label: string, place: Place): Promise<{ verdict: Preview }>;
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
  /** A role made as a command's arguments say it, asked by `asker` beside
   * `held`: answered once a role made is in the catalog this page holds —
   * so a reader asked next finds it — or the page was told the catalog
   * stopped, or `TOLD_PATIENCE_MS` passed; it was made all the same. */
  create(asker: Asker, held: readonly Seat[], form: CommandForm): Promise<CommandAsked>;
  /** What a role made under `label` at `place` would come to, as the
   * catalog judges it now — asked before the save, which is judged again. */
  preview(label: string, place: Place): Promise<Preview>;
  /** A brief with the catalog of `fingerprint` reached someone. */
  rebriefed(fingerprint: string): void;
}

export function createRoleCatalogManager(ports: RoleCatalogPorts): RoleCatalogManager {
  let current: RoleCatalog | null = null;
  let boot: Promise<void> | null = null;
  const listeners = new Set<() => void>();
  let arrive: () => void = () => {};
  const arrived = new Promise<void>((resolve) => {
    arrive = resolve;
  });

  /** A catalog told — in the order Rust told it, which the channel keeps. */
  function install(catalog: RoleCatalog): void {
    configureRoleCatalog(catalog.roles, catalog.head);
    current = catalog;
    arrive();
    for (const listener of [...listeners]) listener();
  }

  /** Whether the catalog held has role `id` in it, or says it stopped —
   * the last it will be told. */
  function told(id: string): boolean {
    return current !== null && (current.roles.some((role) => role.id === id) || current.problems.some((problem) => problem.kind === "catalogStopped"));
  }

  /** Until the catalog held has role `id`, says it stopped, or
   * `TOLD_PATIENCE_MS` passed — looking at the one held first: the catalog
   * travels apart from a create's answer, and may come first. */
  function holding(id: string): Promise<void> {
    if (told(id)) return Promise.resolve();
    return new Promise((resolve) => {
      let timer: ReturnType<typeof setTimeout> | undefined;
      const check = (): void => {
        if (!told(id)) return;
        listeners.delete(check);
        clearTimeout(timer);
        resolve();
      };
      listeners.add(check);
      timer = setTimeout(() => {
        listeners.delete(check);
        resolve();
      }, TOLD_PATIENCE_MS);
    });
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

    get: () => current,

    subscribe(listener: () => void): () => void {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },

    change: (change) => ports.change(change),

    async create(asker, held, form) {
      const answer = await ports.create(asker, held, form);
      if (answer.kind === "asked" && answer.asked.kind === "done") await holding(answer.asked.id);
      return answer;
    },

    preview: async (label, place) => (await ports.preview(label, place)).verdict,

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
  create: rolesCreate,
  preview: rolesPreview,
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
export const createRole = (asker: Asker, held: readonly Seat[], form: CommandForm): Promise<CommandAsked> => manager.create(asker, held, form);
export const previewRole = (label: string, place: Place): Promise<Preview> => manager.preview(label, place);
export const roleCatalogRebriefed = (fingerprint: string): void => manager.rebriefed(fingerprint);
