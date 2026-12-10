import { useCallback, useContext, useRef, type RefCallback } from "react";
import type { SessionId } from "../ipc/generated/lifecycle/SessionId";
import type { Search } from "../ipc/generated/terminal/Search";
import type { Hole, HoleCalls, TerminalSurface } from "./terminalSurface";
import { TerminalSurfaceContext } from "./terminalSurfaceContext";

function useTerminalSurface(): TerminalSurface {
  const surface = useContext(TerminalSurfaceContext);
  if (!surface) throw new Error("TerminalSurfaceProvider is missing");
  return surface;
}

/** A hole `session`'s terminal shows through: its ref — the element is the
 * surface's hole while it is mounted, a view of its own, and let go when it
 * unmounts or shows another terminal — and `search` in its view while
 * there is one. What it calls on goes to the latest `calls`: new ones never
 * move the hole to another view. */
export function useTerminalHole(session: SessionId, calls: HoleCalls): { ref: RefCallback<HTMLElement>; search(search: Search): void } {
  const surface = useTerminalSurface();
  const latest = useRef(calls);
  latest.current = calls;
  const held = useRef<Hole | null>(null);
  const ref = useCallback(
    (element: HTMLElement | null) => {
      if (!element) return undefined;
      const hole = surface.hole(element, session, {
        open: (link, at) => latest.current.open(link, at),
        hint: (at) => latest.current.hint(at),
        find: () => latest.current.find(),
        found: (findings) => latest.current.found(findings),
      });
      held.current = hole;
      return () => {
        if (held.current === hole) held.current = null;
        hole.release();
      };
    },
    [surface, session],
  );
  const search = useCallback((search: Search) => held.current?.search(search), []);
  return { ref, search };
}
