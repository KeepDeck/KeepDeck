import { useLayoutEffect, useRef, useSyncExternalStore, type RefObject } from "react";
import type { DockControls } from "../presentation/dock";
import type { PaneInputFocusSource } from "../presentation/paneInputFocusController";

/** Consume each navigation once, after the destination workspace and its
 * dock have committed. A later visit must not replay the last request. */
export function useDockNavigation(
  source: PaneInputFocusSource,
  stage: {
    tools: RefObject<DockControls | null>;
    active: { id: string } | null;
    selectedPaneId: string | null;
  } | null,
) {
  const request = useSyncExternalStore(source.subscribe, source.getSnapshot, source.getSnapshot);
  const handled = useRef(request);
  useLayoutEffect(() => {
    if (handled.current === request || !stage) return;
    handled.current = request;
    if (request.navigation && request.navigation.workspaceId === stage.active?.id &&
        request.paneId && request.paneId === stage.selectedPaneId) {
      stage.tools.current?.uncover(request.paneId);
    }
  }, [request, stage]);
}
