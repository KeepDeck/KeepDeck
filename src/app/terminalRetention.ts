import type { SessionId } from "../ipc/generated/lifecycle/SessionId";
import type { ViewId } from "../ipc/generated/terminal/ViewId";

/** The surface retains the native view while its renderer comes and goes.
 * Only an attachment may reference an element or its event handlers. */
export interface RetainedTerminal {
  id: ViewId;
  selects: boolean;
  attachment?: { detach(): void; disarm(): void };
  forget(): void;
}

/** One plugin view registration in one workspace instance. A terminal's
 * process and scrollback belong to its session independently of this owner. */
export function createTerminalRetention(workspace: string, interactive: boolean) {
  const kept = new Map<SessionId, RetainedTerminal>();
  let disposed = false;

  function release(session: SessionId) {
    const view = kept.get(session);
    if (!view) return;
    kept.delete(session);
    view.attachment?.detach();
    view.forget();
  }

  return {
    workspace,
    retain(session: SessionId, create: () => RetainedTerminal) {
      if (disposed) return null;
      const view = kept.get(session) ?? create();
      kept.set(session, view);
      return view;
    },
    interactive: () => interactive,
    update(enabled: boolean) {
      interactive = enabled;
      if (!enabled) for (const view of kept.values()) view.attachment?.disarm();
    },
    hide() {
      interactive = false;
      for (const view of kept.values()) view.attachment?.detach();
    },
    release,
    dispose() {
      disposed = true;
      for (const session of kept.keys()) release(session);
    },
  };
}

export type TerminalRetention = ReturnType<typeof createTerminalRetention>;
