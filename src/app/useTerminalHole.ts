import { useCallback, useContext, useRef, type RefCallback } from "react";
import type { SessionId } from "../ipc/generated/lifecycle/SessionId";
import type { HoleLinks, TerminalSurface } from "./terminalSurface";
import { TerminalSurfaceContext } from "./terminalSurfaceContext";

function useTerminalSurface(): TerminalSurface {
  const surface = useContext(TerminalSurfaceContext);
  if (!surface) throw new Error("TerminalSurfaceProvider is missing");
  return surface;
}

/** The ref of a hole `session`'s terminal shows through: the element is the
 * surface's hole while it is mounted, a view of its own, and let go when it
 * unmounts or shows another terminal. Its links go to the latest `links`:
 * new ones never move the hole to another view. */
export function useTerminalHole(session: SessionId, links: HoleLinks): RefCallback<HTMLElement> {
  const surface = useTerminalSurface();
  const latest = useRef(links);
  latest.current = links;
  return useCallback(
    (element: HTMLElement | null) =>
      element
        ? surface.hole(element, session, {
            open: (link, at) => latest.current.open(link, at),
            hint: (at) => latest.current.hint(at),
          })
        : undefined,
    [surface, session],
  );
}
