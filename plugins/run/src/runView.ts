import type { ViewFacts, VisibleView } from "@keepdeck/plugin-api";
import { followRootSelection, initialRootSelection, pickRoot, projectRoots } from "@keepdeck/ui-kit/rootSelection";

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
  const first = projectRoots(initial);
  let targets = first.targets;
  let selection = initialRootSelection(first.input);
  let draft: Draft | null = null;
  let picked: string | null = null;
  let layout: "split" | "expanded" | "hidden" = "split";

  function read() {
    return visible && {
      visit, workspace: visible.workspace, interactive: visible.interactive, targets,
      target: targets.find(({ value }) => value === selection.target), draft, picked,
      logOpen: layout !== "hidden", expanded: layout === "expanded",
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
    picked = id;
    layout = "split";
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
        const next = projectRoots(facts);
        targets = next.targets;
        selection = followRootSelection(selection, next.input);
      }
      if (!visible?.interactive) ticket++;
      publish();
    },
    setTarget(target: string) {
      if (!visible?.interactive || !targets.some((option) => option.value === target)) return;
      selection = pickRoot(selection, target);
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
    toggleExpanded() {
      if (!visible?.interactive || layout === "hidden") return;
      layout = layout === "expanded" ? "split" : "expanded";
      publish();
    },
    hideLog() {
      ticket++;
      layout = "hidden";
      publish();
    },
    dispose() {
      disposed = true;
      visible = null;
      draft = null;
      publish();
      listeners.clear();
    },
  };
}

export type RunModel = ReturnType<typeof createRunModel>;
export type RunSnapshot = NonNullable<ReturnType<RunModel["getSnapshot"]>>;
