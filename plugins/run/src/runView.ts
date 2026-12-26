import type { ViewFacts, VisibleView } from "@keepdeck/plugin-api";
import { followRootSelection, initialRootSelection, workspaceRoots } from "@keepdeck/ui-kit/rootSelection";

interface Draft {
  presetId: string | null;
  command: string;
  name: string;
}

/** One workspace's navigation. A visit can end while a launch is waiting
 * for its port. The manager keeps that run, but its result no longer
 * selects a log in the next visit. */
export function createRunModel(initial: VisibleView) {
  const listeners = new Set<() => void>();
  let disposed = false;
  let visible: VisibleView | null = initial;
  let visit = 0;
  let ticket = 0;
  const first = workspaceRoots(initial);
  let targets = first.targets;
  let selection = initialRootSelection(first.input);
  let draft: Draft | null = null;
  let picked: string | null = null;
  let logOpen = true;
  let armed: string | null = null;

  function read() {
    return visible && {
      visit, workspace: visible.workspace, interactive: visible.interactive, targets,
      target: selection.target, draft, picked, logOpen, armed,
    };
  }
  let snapshot = read();
  function publish() {
    snapshot = read();
    for (const listener of listeners) listener();
  }

  function pick(id: string) {
    if (!visible?.interactive) return;
    ticket++;
    if (id !== picked) armed = null;
    picked = id;
    logOpen = true;
    publish();
  }

  return {
    getSnapshot: () => snapshot,
    subscribe(listener: () => void) {
      listeners.add(listener);
      return () => { listeners.delete(listener); };
    },
    update(facts: ViewFacts) {
      if (disposed) return;
      if (facts.place === "hidden") {
        visible = null;
        visit++;
      } else {
        visible = facts;
        const next = workspaceRoots(facts);
        targets = next.targets;
        selection = followRootSelection(selection, next.input);
      }
      if (!visible?.interactive) {
        ticket++;
        armed = null;
      }
      publish();
    },
    setTarget(target: string) {
      if (!visible?.interactive || !targets.some((option) => option.value === target)) return;
      selection = { ...selection, target };
      publish();
    },
    setDraft(next: Draft | null) {
      if (!visible?.interactive) return;
      draft = next;
      publish();
    },
    pick,
    afterLaunch() {
      const current = ++ticket;
      return (id: string) => { if (current === ticket) pick(id); };
    },
    hideLog() {
      ticket++;
      armed = null;
      logOpen = false;
      publish();
    },
    setInput(id: string, terminal: string | null) {
      if (!visible?.interactive || !logOpen) return;
      ticket++;
      picked = id;
      armed = terminal;
      publish();
    },
    dispose() {
      disposed = true;
      visible = null;
      armed = null;
      draft = null;
      publish();
      listeners.clear();
    },
  };
}

export type RunModel = ReturnType<typeof createRunModel>;
export type RunSnapshot = NonNullable<ReturnType<RunModel["getSnapshot"]>>;
