/**
 * Which agent a chord acts on: the one in front of the person on the stage —
 * the stage's own reading of who stands on it and who is selected
 * (`onStage.ts`), never a copy of it.
 */
import type { AgentInfo } from "../../domain/agents";
import {
  paneDisplayTitle,
  resolveFocus,
  stagePanes,
  type PaneTarget,
  type Project,
  type ProjectView,
} from "../../domain/deck";
import { resolveSelectedPaneId, visiblePanes } from "./onStage";

/**
 * The pane a per-agent hotkey acts on: the active project's selected pane,
 * or its only VISIBLE pane when nothing is selected (an unambiguous target — a
 * solo pane never even carries the selection highlight, [U2]) — the stage's
 * resolved selection (`resolveSelectedPaneId`). Minimized panes are never
 * targeted: a blind chord must not act on an agent that isn't on screen.
 * Null when there is no active project, or a stale/absent selection leaves
 * several candidates. Pure.
 *
 * Shared by ⌘W and ⇧⌘W so the two can never disagree about WHICH agent the
 * user meant — only about what to do with it. Suspended panes placed in the
 * tray are excluded for the same reason minimized panes are, and so is every
 * pane of a team that is not open: the candidates are the stage's slice.
 */
export function paneHotkeyTarget(
  projects: Project[],
  activeId: string,
  viewByProject: Record<string, ProjectView>,
  agents: AgentInfo[],
): PaneTarget | null {
  const project = projects.find((w) => w.id === activeId);
  if (!project) return null;
  const view = viewByProject[project.id];
  const panes = stagePanes(project, view);
  const selected = resolveSelectedPaneId(panes, view);
  const pane = panes.find((candidate) => candidate.id === selected);
  if (!pane) return null;
  return {
    projectId: project.id,
    paneId: pane.id,
    // The label numbers by the pane's ORIGINAL position, like the header.
    label: paneDisplayTitle(pane, project.panes.indexOf(pane), agents),
  };
}

/**
 * The pane the maximize hotkey should toggle. A maximized pane restores no
 * matter what the selection points at — the hotkey is a toggle, and only one
 * pane can be maximized. Otherwise the selected pane maximizes, as the stage
 * resolves it (`resolveSelectedPaneId`). Resolution runs over the VISIBLE
 * panes, mirroring the grid: with all-but-one minimized the survivor is
 * already full-size, and writing a focus the render masks would spring a
 * surprise maximize on the next restore. Null for a visible-solo pane, a
 * stale/absent selection among several panes, or no active project — and
 * at the cards level, where the slice is empty. Pure.
 */
export function maximizeHotkeyTarget(
  projects: Project[],
  activeId: string,
  viewByProject: Record<string, ProjectView>,
): { projectId: string; paneId: string } | null {
  const project = projects.find((w) => w.id === activeId);
  if (!project) return null;
  const view = viewByProject[project.id];
  const panes = stagePanes(project, view);
  const visible = visiblePanes(panes, view);
  if (visible.length <= 1) return null;
  const paneId = resolveFocus(visible, view?.focus) ?? resolveSelectedPaneId(panes, view);
  return paneId === undefined ? null : { projectId: project.id, paneId };
}
