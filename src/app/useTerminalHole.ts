import { useCallback, useContext, type RefCallback } from "react";
import type { SessionId } from "../ipc/generated/lifecycle/SessionId";
import type { TerminalSurface } from "./terminalSurface";
import { TerminalSurfaceContext } from "./terminalSurfaceContext";

function useTerminalSurface(): TerminalSurface {
  const surface = useContext(TerminalSurfaceContext);
  if (!surface) throw new Error("TerminalSurfaceProvider is missing");
  return surface;
}

/** The ref of a hole `session`'s terminal shows through: the element is the
 * surface's hole while it is mounted, a view of its own, and let go when it
 * unmounts or shows another terminal. */
export function useTerminalHole(session: SessionId): RefCallback<HTMLElement> {
  const surface = useTerminalSurface();
  return useCallback((element: HTMLElement | null) => (element ? surface.hole(element, session) : undefined), [surface, session]);
}
