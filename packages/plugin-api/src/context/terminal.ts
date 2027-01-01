import { errorMessage } from "./authoring.ts";
import type { PluginSessions, PluginTerminalHandle } from "./services.ts";
import type { WorkspaceRef } from "./snapshots.ts";

type Spawn = NonNullable<PluginSessions["spawnTerminal"]>;

/** One opening of a host terminal. The program can exit before the handle
 * arrives. Deliver those events independently, and give a late handle back
 * to the owner for release if this attempt was retired in the meantime. */
export async function openPluginTerminal(
  spawn: Spawn,
  { id, instance }: WorkspaceRef,
  /** The place is not optional here: what a tab starts is the project's. */
  options: Parameters<Spawn>[0] & { cwd: string; place: string },
  events: {
    current(): boolean;
    opened(handle: PluginTerminalHandle): void;
    retired(handle: PluginTerminalHandle): void;
    exited(code: number | null): void;
    failed(message: string): void;
  },
): Promise<void> {
  let handle: PluginTerminalHandle;
  try {
    handle = await spawn({ ...options, expectedWorkspace: { id, instance } }, (code) => {
      if (events.current()) events.exited(code);
    });
  } catch (error) {
    if (events.current()) events.failed(errorMessage(error));
    return;
  }
  if (events.current()) events.opened(handle);
  else events.retired(handle);
}
