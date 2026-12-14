import { useEffect, useRef } from "react";
import { pathsAreImages } from "../ipc/app";
import { STAGE_DRAG_START_PX, useDragManager } from "../ui/dragManager";
import { deliverPathsToPoint } from "./dragDrop";

/**
 * Deliver an in-app POINTER drag of a file path onto the pane under the cursor.
 * A drag source (the Files plugin's tree) tags each row with the file path in a
 * `data-kd-drag-path` attribute; pressing and dragging a row shows a small
 * floating label, and releasing over a pane writes the path into that pane's
 * PTY — the same delivery the OS file drop uses (`useDragDrop`).
 *
 * Pointer events, NOT HTML5 drag-and-drop: Tauri's native OS drag-drop handler
 * (required for Finder file drops) disables HTML5 DnD inside the webview, so a
 * `dragstart`/`drop` approach never fires. Pointer events are not intercepted.
 * The press is caught document-level in CAPTURE phase, wherever the row is
 * rendered, and handed to the app's one drag manager: it owns the session —
 * what ends it (Escape, the window lost or resized…) and the click after a
 * drop — while this hook keeps its row's threshold, label and delivery. The
 * gesture's moves and release stop where the manager hears them, so the
 * terminal under the cursor never sees them; hit-testing is by coordinate
 * (`presentation/stage/dropZones.paneAtPoint`), so it works over a
 * terminal's hole without the panes knowing about it. `onDropped` fires with
 * the pane id so the caller can focus it.
 */
const DRAG_PATH_ATTR = "data-kd-drag-path";

export function usePaneDrag(onDropped: (paneId: string) => void) {
  const drags = useDragManager();
  const droppedRef = useRef(onDropped);
  droppedRef.current = onDropped;

  useEffect(() => {
    let ghost: HTMLElement | null = null; // shown once the press becomes a drag
    let end: (() => void) | null = null; // ends this hook's own session quietly

    const dropGhost = () => {
      ghost?.remove();
      ghost = null;
    };

    const onPointerDown = (event: PointerEvent) => {
      const source =
        event.target instanceof Element ? event.target.closest(`[${DRAG_PATH_ATTR}]`) : null;
      const path = source?.getAttribute(DRAG_PATH_ATTR);
      if (!path) return;
      const started = drags.start(event, {
        source: path,
        startThresholdPx: STAGE_DRAG_START_PX,
        onStart: () => {
          dropGhost();
          ghost = makeGhost(path);
          document.body.appendChild(ghost);
        },
        onMove: ({ current, event: moved }) => {
          // Keep the terminal out of our drag's pointer stream.
          moved?.stopPropagation();
          if (ghost) moveGhost(ghost, current.x, current.y);
        },
        onDrop: ({ current, event: released }) => {
          released?.stopPropagation();
          dropGhost();
          void deliverPathsToPoint([path], current, pathsAreImages).then((id) => {
            if (id) droppedRef.current(id);
          });
        },
        onCancel: dropGhost,
      });
      // A press refused leaves this hook's own session, and its end, as they were.
      if (started) end = started;
    };

    document.addEventListener("pointerdown", onPointerDown, true);
    return () => {
      document.removeEventListener("pointerdown", onPointerDown, true);
      end?.();
      dropGhost();
    };
  }, [drags]);
}

function makeGhost(path: string): HTMLElement {
  const el = document.createElement("div");
  el.className = "pane-drag-ghost";
  el.textContent = baseName(path);
  return el;
}

function moveGhost(el: HTMLElement, x: number, y: number): void {
  el.style.transform = `translate(${x + 12}px, ${y + 14}px)`;
}

function baseName(path: string): string {
  const index = Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\"));
  return index < 0 ? path : path.slice(index + 1);
}
