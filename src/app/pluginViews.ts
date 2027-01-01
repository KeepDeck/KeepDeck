import { errorMessage, type ProjectPlace, type ViewContribution, type ViewInstance, type VisibleView } from "@keepdeck/plugin-api";
import type { Contribution, ContributionRegistry } from "../plugins/registries/contributions";
import { createTerminalRetention, type TerminalRetention } from "./terminalRetention";
import type { SessionId } from "../ipc/generated/lifecycle/SessionId";
import type { PluginCrash } from "./pluginHealth";

export type ViewRegistration = Contribution<ViewContribution>;

interface Assignment {
  registration: ViewRegistration;
  facts: VisibleView;
  onOpenPreview(): void;
}

interface Slot {
  registration: ViewRegistration;
  workspace: string;
  instance?: ViewInstance;
  delivered?: string;
  terminals: TerminalRetention;
  renderer?: Renderer;
}

export interface Renderer {
  key: number;
  registration: ViewRegistration;
  workspace: string;
  content: { terminals: TerminalRetention; Component: ViewInstance["Component"]; fail(error: unknown): void } | { crash: PluginCrash };
}

/** Runtime lifetime. A renderer may come and go without retiring its instance.
 * Only registration and workspace removal end the corresponding slots. */
export function createPluginViews(
  registry: ContributionRegistry<ViewContribution>,
  workspaceExists: (instance: string) => boolean,
  report: (pluginId: string, message: string) => void,
  /** The project's places for a plugin that may start something in them. */
  placesFor: (pluginId: string, instance: string) => readonly ProjectPlace[] | undefined,
) {
  const slots = new Set<Slot>();
  const listeners = new Set<() => void>();
  let snapshot: readonly Renderer[] = [];
  let active: Slot | undefined;
  let nextKey = 0;

  function publish() {
    snapshot = Array.from(slots).flatMap(({ renderer }) => renderer ?? []);
    for (const listener of listeners) listener();
  }

  function release(slot: Slot) {
    const { instance, registration } = slot;
    delete slot.instance;
    slot.terminals.dispose();
    if (slot === active) active = undefined;
    try {
      instance?.dispose();
    } catch (error) {
      report(registration.pluginId, `dispose "${registration.entry.id}": ${errorMessage(error)}`);
    }
  }

  function removeStale() {
    const live = registry.list();
    const removed = Array.from(slots).filter((slot) =>
      !live.includes(slot.registration) || !workspaceExists(slot.workspace));
    if (!removed.length) return;
    for (const slot of removed) slots.delete(slot);
    for (const slot of removed) release(slot);
    publish();
  }
  registry.subscribe(removeStale);

  function fail(slot: Slot, error: unknown) {
    if (!slots.has(slot)) return;
    const { registration, workspace } = slot;
    const { pluginId, entry } = registration;
    const detail = error instanceof Error ? error.stack ?? error.message : errorMessage(error);
    const crash: PluginCrash = { pluginId, surfaceKind: "tab", surfaceId: entry.id, detail };
    slot.renderer = { key: ++nextKey, workspace, registration, content: { crash } };
    release(slot);
    report(pluginId, `view "${entry.id}": ${detail}`);
    publish();
  }

  function live(request: Assignment) {
    return registry.list().includes(request.registration) && workspaceExists(request.facts.workspace.instance);
  }

  function present(request: Assignment | null) {
    if (request && !live(request)) return;
    const previous = active;
    const workspace = request?.facts.workspace.instance;
    if (previous && (previous.registration !== request?.registration || previous.workspace !== workspace)) {
      active = undefined;
      delete previous.delivered;
      previous.terminals.hide();
      try {
        previous.instance?.update({ place: "hidden" });
      } catch (error) {
        fail(previous, error);
      }
    }
    // A hidden callback can retire the requested workspace or registration.
    if (!request || !workspace || !live(request)) return;
    const { registration, onOpenPreview } = request;
    const places = placesFor(registration.pluginId, workspace);
    const facts = places ? { ...request.facts, places } : request.facts;
    // Compare the wire projection. Deck updates can replace its source
    // without changing any of the facts visible to a plugin.
    const delivered = JSON.stringify(facts);
    const existing = Array.from(slots).find((s) => s.registration === registration && s.workspace === workspace);
    if (existing) {
      if (!existing.instance || delivered === existing.delivered) return;
      active = existing;
      existing.delivered = delivered;
      existing.terminals.update(facts.interactive);
      try {
        existing.instance.update(facts);
      } catch (error) {
        fail(existing, error);
      }
      return;
    }

    const slot: Slot = {
      registration, workspace, delivered, terminals: createTerminalRetention(workspace, facts.interactive),
    };
    slots.add(slot);
    active = slot;
    try {
      const { entry } = registration;
      slot.instance = entry.create(facts, entry.detachable ? {
        onOpenPreview: () => { if (active === slot) onOpenPreview(); },
      } : undefined);
      // A factory can synchronously unregister itself.
      if (!slots.has(slot)) return release(slot);
      const content = { terminals: slot.terminals, Component: slot.instance.Component, fail: (error: unknown) => fail(slot, error) };
      slot.renderer = { key: ++nextKey, registration, workspace, content };
    } catch (error) {
      return fail(slot, error);
    }
    publish();
  }

  // The command and the dock read the same failures. An instance failure
  // belongs to one workspace, an overlay failure to the whole plugin.
  function stateFor(
    registration: ViewRegistration,
    workspace: string,
    crashes: readonly PluginCrash[],
    renderers: readonly Renderer[] = snapshot,
  ) {
    const renderer = renderers.find((r) =>
      r.registration === registration && r.workspace === workspace);
    const overlays = crashes.filter((c) =>
      c.pluginId === registration.pluginId && c.surfaceKind === "overlay");
    const failed = overlays.length > 0 || (!!renderer && "crash" in renderer.content);
    return { renderer, overlays, failed };
  }

  return {
    releaseTerminal(session: SessionId) {
      for (const slot of slots) slot.terminals.release(session);
    },
    stateFor,
    present,
    removeStale,
    getSnapshot: () => snapshot,
    subscribe(listener: () => void) {
      listeners.add(listener);
      return () => { listeners.delete(listener); };
    },
  };
}

export type PluginViews = ReturnType<typeof createPluginViews>;
