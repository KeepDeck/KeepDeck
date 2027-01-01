import {
  errorMessage, openPluginTerminal,
  type PluginLogger, type PluginSessions, type PluginTerminalHandle, type WorkspaceRef,
} from "@keepdeck/plugin-api";

type Status =
  | { kind: "starting" }
  | { kind: "running" }
  | { kind: "exited"; code: number | null }
  | { kind: "failed"; message: string };

export interface Shell {
  id: number;
  cwd: string;
  label: string;
  status: Status;
  terminal?: string;
}

interface State {
  shells: readonly Shell[];
  selected?: number;
}

const empty: State = { shells: [] };

/** A workspace instance is never reused. Keep the sessions and selection
 * for its lifetime, independently of whether a dock component is mounted. */
export function createShellManager(spawn: NonNullable<PluginSessions["spawnTerminal"]>, log: PluginLogger) {
  const groups = new Map<string, { state: State; serial: number; handles: Map<number, PluginTerminalHandle> }>();
  const listeners = new Set<() => void>();
  const notify = () => listeners.forEach((listener) => listener());
  const release = (handle: PluginTerminalHandle) => {
    void handle.close().catch((error) => log.warn(errorMessage(error)));
  };

  function open(workspace: WorkspaceRef, { cwd, place }: { cwd: string; place: string }, label: string) {
    const { instance } = workspace;
    const group = groups.get(instance) ?? { state: empty, serial: 0, handles: new Map<number, PluginTerminalHandle>() };
    groups.set(instance, group);
    const id = ++group.serial;
    const shell: Shell = { id, cwd, label, status: { kind: "starting" } };
    group.state = { shells: [...group.state.shells, shell], selected: id };
    notify();

    function patch(update: (item: Shell) => Shell) {
      group.state = {
        ...group.state,
        shells: group.state.shells.map((item) => item.id === id ? update(item) : item),
      };
      notify();
    }

    // Omitting command and args asks the host for the user's interactive shell.
    void openPluginTerminal(spawn, workspace, { cwd, place, cols: 120, rows: 30 }, {
      current: () => groups.get(instance) === group && group.state.shells.some((item) => item.id === id),
      retired: release,
      opened(handle) {
        group.handles.set(id, handle);
        patch((item) => ({
          ...item,
          terminal: handle.id,
          status: item.status.kind === "starting" ? { kind: "running" } : item.status,
        }));
      },
      exited: (code) => patch((item) => ({ ...item, status: { kind: "exited", code } })),
      failed: (message) => patch((item) => ({ ...item, status: { kind: "failed", message } })),
    });
    return id;
  }

  function closeWorkspace({ instance }: WorkspaceRef) {
    const group = groups.get(instance);
    if (!group) return;
    groups.delete(instance);
    notify();
    group.handles.forEach(release);
  }

  return {
    open,
    select({ instance }: WorkspaceRef, selected: number) {
      const group = groups.get(instance);
      if (!group || !group.state.shells.some((item) => item.id === selected)) return;
      group.state = { ...group.state, selected };
      notify();
    },
    close({ instance }: WorkspaceRef, id: number) {
      const group = groups.get(instance);
      if (!group) return;
      const shells = group.state.shells.filter((item) => item.id !== id);
      const selected = id === group.state.selected ? shells[shells.length - 1]?.id : group.state.selected;
      group.state = { shells, selected };
      notify();
      const handle = group.handles.get(id);
      group.handles.delete(id);
      if (handle) release(handle);
    },
    closeWorkspace,
    dispose() {
      const all = [...groups.values()];
      groups.clear();
      notify();
      listeners.clear();
      for (const group of all) group.handles.forEach(release);
    },
    read: ({ instance }: WorkspaceRef) => groups.get(instance)?.state ?? empty,
    subscribe(listener: () => void) {
      listeners.add(listener);
      return () => { listeners.delete(listener); };
    },
  };
}

export type ShellManager = ReturnType<typeof createShellManager>;
