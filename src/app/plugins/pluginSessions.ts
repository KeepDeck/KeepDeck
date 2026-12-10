/**
 * A plugin's own PTY processes (`ctx.services.sessions`), as the host
 * launches them: under a lease the lifecycle grants the plugin in the
 * workspace it was started from — no pane, no folder of ours. The
 * workspace's close stops them; a handle's close stops that exact session.
 * The plugin names neither the lease nor the workspace.
 *
 * A process's bytes go to the plugin (`spawn`), or to a terminal the host
 * keeps and draws (`spawnTerminal`). Such a terminal is the plugin's, and
 * its history stays after the program exits: it is released when the
 * plugin closes its handle or when the workspace it was started in closes
 * — at once if that lifetime closed while the terminal was opening — and
 * by no other path but the end of the page life.
 */
import { errorMessage, type PluginSessionEvent, type PluginSessionHandle, type PluginSpawnOptions, type PluginTerminalHandle, type WorkspaceRef } from "@keepdeck/plugin-api";
import type { LaunchOwner } from "../../ipc/generated/lifecycle/LaunchOwner";
import type { LeaseAsk } from "../../ipc/generated/lifecycle/LeaseAsk";
import type { PermitId } from "../../ipc/generated/lifecycle/PermitId";
import type { Reply } from "../../ipc/generated/lifecycle/Reply";
import type { SessionId } from "../../ipc/generated/lifecycle/SessionId";
import type { SessionMode } from "../../ipc/generated/pty/SessionMode";
import { log } from "../../ipc/log";
import type { Session, SessionEvent, SpawnOptions } from "../../ipc/session";
import { noAnswerText, refusalText } from "../../presentation/lifecycleWords";

export interface PluginSessionsDeps {
  lease(ask: LeaseAsk): Promise<Reply>;
  /** The workspace a plugin's process now belongs to — the one on screen,
   * in its lifetime — or null with none open. */
  workspace(): WorkspaceRef | null;
  /** The window's claim of its terminals, once it is in: a terminal opened
   * before it would have no screen, for good. */
  claimed(): Promise<unknown>;
  open(opts: SpawnOptions, permit: PermitId, owner: LaunchOwner, onEvent: (event: SessionEvent) => void): Promise<Session>;
}

export interface PluginSessionsBackend {
  spawn(pluginId: string, opts: PluginSpawnOptions, onEvent: (event: PluginSessionEvent) => void): Promise<PluginSessionHandle>;
  spawnTerminal(pluginId: string, opts: PluginSpawnOptions, onExit: (code: number | null) => void): Promise<PluginTerminalHandle>;
  /** `workspace`'s lifetime closed: every terminal a plugin started in it
   * is closed — stopped if it runs, and released — and so is one that
   * opens in it from now on. */
  workspaceClosed(workspace: WorkspaceRef): Promise<void>;
  /** The session of `pluginId`'s terminal `terminal`, until it is closed;
   * none for another plugin's. */
  terminalOf(pluginId: string, terminal: string): SessionId | null;
}

/** A terminal the host keeps for a plugin: whose, started in which
 * workspace's lifetime, in which session, and how it closes. */
interface PluginTerminal {
  pluginId: string;
  workspace: WorkspaceRef;
  session: SessionId;
  close(): Promise<void>;
}

/** The launch a plugin's own process is leased as: the plugin's, in the
 * workspace it is started from, in the folder it starts in — the one the
 * spawn door admits it into, and the machine holds while it runs — or in
 * none. */
export function pluginLaunch(pluginId: string, workspace: string, cwd: string | null): Extract<LeaseAsk, { kind: "launch" }> {
  return { kind: "launch", workspace, owner: { kind: "plugin", plugin: pluginId, workspace }, dir: cwd };
}

export function createPluginSessions(deps: PluginSessionsDeps): PluginSessionsBackend {
  /** The plugins' terminals that are not closed, by terminal id. */
  const terminals = new Map<string, PluginTerminal>();
  /** The workspace lifetimes that closed: a lifetime is never opened again,
   * so a terminal that opens in one is closed at once. */
  const closed = new Set<string>();

  /** The workspace on screen, which a plugin's process is started in. */
  function workspaceOnScreen(): WorkspaceRef {
    const workspace = deps.workspace();
    if (workspace === null) throw new Error("no workspace is open to run a plugin's process in");
    return workspace;
  }

  /** Open `pluginId`'s process in `workspace` under the plugin's lease, its
   * output going where `mode` says. */
  async function launch(pluginId: string, workspace: WorkspaceRef, opts: PluginSpawnOptions, mode: SessionMode, onEvent: (event: SessionEvent) => void): Promise<Session> {
    // One folder for the lease and the spawn: the door admits the process
    // only into the folder its lease names.
    const cwd = opts.cwd ?? null;
    const ask = pluginLaunch(pluginId, workspace.id, cwd);
    const reply = await deps.lease(ask);
    if (reply.kind !== "answered") throw new Error(noAnswerText(reply));
    if (reply.answer.kind === "refused") throw new Error(refusalText(reply.answer.refusal));
    if (reply.answer.kind !== "leased") throw new Error(`the lifecycle answered a launch lease with "${reply.answer.kind}"`);
    return deps.open(
      { command: opts.command ?? null, args: opts.args ?? [], env: opts.env ?? [], cwd, cols: opts.cols, rows: opts.rows, mode },
      reply.answer.permit,
      ask.owner,
      onEvent,
    );
  }

  return {
    async spawn(pluginId, opts, onEvent) {
      // A plugin that renders its process itself: the raw bytes come to it.
      const session = await launch(pluginId, workspaceOnScreen(), opts, "bytes", (event) =>
        onEvent(event.type === "output" ? { type: "output", bytes: event.bytes } : { type: "exit", code: event.code }),
      );
      return {
        id: String(session.id),
        write: session.write,
        resize: session.resize,
        close: () => session.stop().then(() => {}),
      };
    },
    async spawnTerminal(pluginId, opts, onExit) {
      const workspace = workspaceOnScreen();
      await deps.claimed();
      // The output goes to the window's terminals, never to the page: what
      // the session's channel tells is its exit alone.
      const session = await launch(pluginId, workspace, opts, "pane", (event) => {
        if (event.type === "exit") onExit(event.code);
      });
      const id = String(session.id);
      let closing: Promise<void> | null = null;
      const close = (): Promise<void> =>
        (closing ??= (async () => {
          terminals.delete(id);
          await session.stop().catch((thrown: unknown) => {
            // Usually "already gone": nothing is left to stop.
            log.debug("web:plugin", `${pluginId}: stopping terminal ${id} failed: ${errorMessage(thrown)}`);
          });
          await session.release();
        })());
      terminals.set(id, { pluginId, workspace, session: session.id, close });
      // Its workspace closed while it opened: it goes as if it had been
      // there, and the plugin's handle is spent.
      if (closed.has(workspace.instance)) await close();
      return { id, stop: () => session.stop().then(() => {}), close };
    },
    async workspaceClosed(workspace) {
      closed.add(workspace.instance);
      await Promise.all([...terminals.values()].filter((terminal) => terminal.workspace.instance === workspace.instance).map((terminal) => terminal.close()));
    },
    terminalOf(pluginId, terminal) {
      const kept = terminals.get(terminal);
      return kept?.pluginId === pluginId ? kept.session : null;
    },
  };
}
