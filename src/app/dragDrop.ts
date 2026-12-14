import {
  paneAtPoint,
  type DropSurface,
  type PaneRect,
  type Rect,
} from "../presentation/stage/dropZones";
import { DROP_BLOCKER_ATTR } from "@keepdeck/ui-kit/dropBlocker";
import { log } from "../ipc/log";
import { inputTerminal } from "../ipc/terminal";
import { livePaneSession } from "./ptyManager";
import { errorMessage } from "@keepdeck/plugin-api";

/** Narrow a live element's box to the plain rect the hit-test works in. */
function rectOf(el: Element): Rect {
  const r = el.getBoundingClientRect();
  return { left: r.left, top: r.top, right: r.right, bottom: r.bottom };
}

/**
 * Snapshot the live viewport rects of the panes in the ACTIVE workspace.
 * Module-private on purpose: panes alone are half an answer, and an export
 * would let a future drop path hand them to `paneAtPoint` with no blockers —
 * spelling, in one plausible line, exactly the bug the blockers exist to stop.
 * Scoped to the non-hidden workspace layer (`.deck__workspace`) so a drop
 * can't resolve to a pane in an inactive workspace stacked at the same
 * coordinates (inactive layers are visibility:hidden — their rects are real).
 * Panes that are display:none (minimized, or hidden behind a maximize) yield
 * zero-size rects no drop point can hit.
 */
function collectPaneRects(doc: Document = document): PaneRect[] {
  return Array.from(
    doc.querySelectorAll<HTMLElement>(
      ".deck__workspace:not(.deck__workspace--hidden) [data-pane-id]",
    ),
  ).map((el) => ({ id: el.dataset.paneId ?? "", rect: rectOf(el) }));
}

/**
 * Snapshot the live viewport rects of the surfaces covering the stage — a
 * floating dock, a plugin's overlay — which a point dropped on them must not
 * pass to what lies under: a file from Finder, a tree row, a tile moved by
 * its header. The one reader of them, for every drop.
 *
 * Who blocks is declared by the surfaces themselves (`DROP_BLOCKER_ATTR`, in
 * ui-kit so every surface that needs it can reach it), not enumerated here, so
 * a new one arrives with the code that renders it rather than by someone
 * remembering this function exists. A surface that is present but not laid out
 * (a hidden overlay) reports a zero rect, which contains no point — so absence
 * needs no special case.
 */
export function dropBlockers(doc: Document = document): Rect[] {
  return Array.from(doc.querySelectorAll(`[${DROP_BLOCKER_ATTR}]`)).map(rectOf);
}

/**
 * Snapshot everything a drop point can land on — the panes, and the surfaces
 * covering them (`dropBlockers`). Both halves are read synchronously here, so
 * they describe the same layout: a point must not clear a blocker that has
 * since moved across it.
 */
function collectDropSurface(doc: Document = document): DropSurface {
  return { panes: collectPaneRects(doc), blockers: dropBlockers(doc) };
}

/**
 * Insert dropped paths into the target pane's input: its terminal frames
 * them — an image's path so the agent attaches it, others as typed. Returns
 * false when there is no target pane, nothing to insert, or no live session
 * behind the pane.
 *
 * Module-private, like the pane snapshot and for the same reason: it is the
 * write step alone, reachable without the blocker hit-test, the empty-path
 * filter or the image sniff. Exported, it would be the shortest way to type a
 * path into a pane — and the shortest way is the one the next surface takes.
 */
async function deliverDrop(
  paneId: string | null,
  paths: string[],
  isImage: boolean[],
): Promise<boolean> {
  const session = paneId ? livePaneSession(paneId) : null;
  if (session === null || paths.length === 0) return false;
  const dropped = paths.map((path, i) => ({ path, image: isImage[i] ?? false }));
  return (await inputTerminal(session, { kind: "drop", paths: dropped })) === "taken";
}

/**
 * Deliver `paths` released at `point`: hit-test the pane under the point
 * against `surface`, decide image-vs-text, and write them into that pane's
 * PTY. Returns the target pane id on delivery, else null.
 *
 * The WHOLE sequence, for both ways a file can be dropped — an OS drop from
 * Finder ([`useDragDrop`]) and a pointer drag of a plugin tree row
 * ([`usePaneDrag`]). Each used to assemble these steps for itself, which is
 * how they came to disagree about a failed image sniff: one traced it, the
 * other swallowed it, so the same backend failure was diagnosable through one
 * entry point and invisible through the other.
 *
 * The surface is read HERE rather than taken as an argument. A caller holding
 * a `DropSurface` can hand over one with no blockers — a plausible line that
 * silently restores the bug the blockers exist to stop — and neither call site
 * has anything to gain from owning that read. `doc` is the only seam, so a
 * test drives the real reader over a document it controls.
 *
 * Pointer-based, not HTML5 drag-and-drop: Tauri's native OS drag-drop (needed
 * for Finder file drops) disables HTML5 DnD inside the webview. `isImageOf` is
 * injected (the `paths_are_images` IPC in the app, a fake in tests).
 */
export async function deliverPathsToPoint(
  paths: string[],
  point: { x: number; y: number },
  isImageOf: (paths: string[]) => Promise<boolean[]>,
  doc: Document = document,
): Promise<string | null> {
  const dropped = paths.filter((path) => path !== "");
  if (dropped.length === 0) return null;
  const id = paneAtPoint(point.x, point.y, collectDropSurface(doc));
  if (!id) return null;
  // A sniff that fails is not a drop that fails — the paths still go in, as
  // text. Traced, because a silently degraded drop looks like a working one.
  const isImage = await isImageOf(dropped).catch((e: unknown) => {
    log.debug("web:dnd", `image sniff failed, treating drop as text: ${errorMessage(e)}`);
    return dropped.map(() => false);
  });
  return (await deliverDrop(id, dropped, isImage)) ? id : null;
}
