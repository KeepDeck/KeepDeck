import type { Pane, Project } from "../domain/deck";

type Address = { readonly project: Project; readonly pane: Pane };

// Deck updates replace the projects array. Share only the pane lookup for
// that version. A terminal, reporter pin or plan can change independently.
const panesByDeck = new WeakMap<readonly Project[], Map<string, Address>>();

export function paneAddress(projects: readonly Project[], paneId: string): Address | undefined {
  let panes = panesByDeck.get(projects);
  if (!panes) {
    panes = new Map<string, Address>();
    for (const project of projects) {
      for (const pane of project.panes) {
        const id = pane.id;
        if (!panes.has(id)) panes.set(id, { project, pane });
      }
    }
    panesByDeck.set(projects, panes);
  }
  return panes.get(paneId);
}
