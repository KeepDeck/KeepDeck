import { useCallback, useContext, useLayoutEffect, useRef, type RefCallback } from "react";
import type { SessionId } from "../ipc/generated/lifecycle/SessionId";
import type { HoleForm } from "../ipc/generated/terminal/HoleForm";
import type { Search } from "../ipc/generated/terminal/Search";
import type { Hole, HoleCalls, TerminalSurface } from "./terminalSurface";
import { TerminalRetentionContext } from "./runtimeContext";
import { TerminalSurfaceContext } from "./terminalSurfaceContext";

/** An agent can start before it has a session and a mounted hole. */
export function useCoveredFocus() {
  return useContext(TerminalSurfaceContext)?.coveredFocus;
}

function useTerminalSurface(): TerminalSurface {
  const surface = useContext(TerminalSurfaceContext);
  if (!surface) throw new Error("TerminalSurfaceProvider is missing");
  return surface;
}

/** A hole `session`'s terminal shows through: its ref — the element is the
 * surface's hole while it is mounted, a view of its own, and let go when it
 * unmounts or shows another terminal — and `search` in its view while
 * there is one. The person's input through it reaches the program while
 * `input` says so, and it is of `form` — a tile's hole's form, none for any
 * other — from the hole's first layout on; a change of either tells the
 * hole it has, never moving it to another view. What it calls on goes to
 * the latest `calls`: new ones never move the hole either. */
export function useTerminalHole(
  session: SessionId,
  input: boolean,
  form: HoleForm | null,
  calls: HoleCalls,
): { ref: RefCallback<HTMLElement>; search(search: Search): void } {
  const surface = useTerminalSurface();
  const retention = useContext(TerminalRetentionContext);
  const latest = useRef(calls);
  latest.current = calls;
  const takes = useRef(input);
  takes.current = input;
  const formed = useRef(form);
  formed.current = form;
  const held = useRef<Hole | null>(null);
  const ref = useCallback(
    (element: HTMLElement | null) => {
      if (!element) return undefined;
      const hole = surface.hole(element, session, {
        open: (link, at) => latest.current.open(link, at),
        hint: (at) => latest.current.hint(at),
        find: () => latest.current.find(),
        findBar: () => latest.current.findBar?.() ?? null,
        found: (findings) => latest.current.found(findings),
        late: (late) => latest.current.late(late),
        unreadable: (unreadable) => latest.current.unreadable(unreadable),
        unreached: () => latest.current.unreached(),
        lost: (lost) => latest.current.lost(lost),
        copied: (refused) => latest.current.copied(refused),
      }, retention);
      hole.input(takes.current);
      hole.form(formed.current);
      held.current = hole;
      return () => {
        if (held.current === hole) held.current = null;
        hole.release();
      };
    },
    [surface, session, retention],
  );
  // The host can revoke input between renders. A batched block and
  // unblock may leave the same prop, so reconcile it on every commit.
  useLayoutEffect(() => {
    held.current?.input(input);
  });
  useLayoutEffect(() => {
    held.current?.form(form);
  }, [form]);
  const search = useCallback((search: Search) => held.current?.search(search), []);
  return { ref, search };
}
