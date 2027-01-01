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
 * plugin closes its handle or when the lifecycle forgets the workspace it
 * was started in (`releaseWorkspace`, the machine's command once its
 * sessions are over) — at once if that happened while the terminal was
 * opening — and by no other path but the end of the page life.
 */
import { errorMessage, type PluginSessions, type PluginSessionEvent, type PluginSessionHandle, type PluginSpawnOptions, type PluginTerminalHandle, type WorkspaceRef } from "@keepdeck/plugin-api";
import type { LaunchOwner } from "../../ipc/generated/lifecycle/LaunchOwner";
import type { LeaseAsk } from "../../ipc/generated/lifecycle/LeaseAsk";
import type { PermitId } from "../../ipc/generated/lifecycle/PermitId";
import type { Reply } from "../../ipc/generated/lifecycle/Reply";
import type { SessionId } from "../../ipc/generated/lifecycle/SessionId";
import type { SessionMode } from "../../ipc/generated/pty/SessionMode";
import { log } from "../../ipc/log";
import type { Session, SessionEvent, SpawnOptions } from "../../ipc/session";
import { placeOf } from "../pluginSnapshots";
import { noAnswerText, refusalText, terminalWorkspaceChanged } from "../../presentation/lifecycleWords";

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
  spawnTerminal(pluginId: string, ...args: Parameters<NonNullable<PluginSessions["spawnTerminal"]>>): Promise<PluginTerminalHandle>;
  /** The lifecycle forgot `workspace`: every terminal a plugin kept in it
   * is closed — stopped if it runs, and released; one its plugin is closing
   * already, waited for — and so is one that opens in it from now on.
   * Whether any was kept; once every close ended, the failure of one. */
  releaseWorkspace(workspace: string): Promise<boolean>;
  /** The session of `pluginId`'s terminal `terminal`, until it is closed;
   * none for another plugin's. */
  terminalOf(pluginId: string, terminal: string, workspace?: string): SessionId | null;
  /** Whose terminal `session` is, and the workspace it was started in, until
   * its close ends; none for a session that is no plugin's terminal. */
  ownerOf(session: SessionId): { pluginId: string; workspace: string } | null;
}

/** A terminal the host keeps for a plugin: whose, started in which
 * workspace, in which session, and how it closes — and whether its close
 * began, which names it to nobody from then on. */
interface PluginTerminal {
  pluginId: string;
  workspace: WorkspaceRef;
  session: SessionId;
  closing: boolean;
  close(): Promise<void>;
}

/** The launch a plugin's own process is leased as: the plugin's, in the
 * workspace it is started from, in the folder it starts in — the one the
 * spawn door admits it into, and the machine holds while it runs — or in
 * none. */
export function pluginLaunch(pluginId: string, workspace: string, cwd: string | null): Extract<LeaseAsk, { kind: "launch" }> {
  return { kind: "launch", workspace, owner: { kind: "plugin", plugin: pluginId, workspace }, dir: cwd };
}

/** The same launch as the project's own, in a place that has to be attached
 * still. One that names no place is refused here: it must not go on as a
 * launch without one. */
function projectLaunch(pluginId: string, workspace: string, cwd: string | null, id: string | undefined): Extract<LeaseAsk, { kind: "project" }> {
  const place = id === undefined ? null : placeOf(id);
  if (!place || cwd === null) throw new Error(refusalText({ kind: "notFound" }));
  return { kind: "project", workspace, plugin: pluginId, place, dir: cwd };
}

export function createPluginSessions(
  deps: PluginSessionsDeps,
  releaseView?: (session: SessionId) => void,
): PluginSessionsBackend {
  /** The plugins' terminals whose close has not ended, by terminal id. */
  const terminals = new Map<string, PluginTerminal>();
  // Forget only openings already under way. A new workspace instance may
  // reuse the same public id after the lifecycle has forgotten the old one.
  const opening = new Set<{ workspace: string; forgotten: boolean }>();

  /** The workspace on screen, which a plugin's process is started in. */
  function workspaceOnScreen(): WorkspaceRef {
    const workspace = deps.workspace();
    if (workspace === null) throw new Error("no workspace is open to run a plugin's process in");
    return workspace;
  }

  /** Open `pluginId`'s process in `workspace` under the plugin's lease, its
   * output going where `mode` says. */
  async function launch(pluginId: string, workspace: WorkspaceRef, opts: PluginSpawnOptions & { place?: string }, mode: SessionMode, onEvent: (event: SessionEvent) => void): Promise<Session> {
    // One folder for the lease and the spawn: the door admits the process
    // only into the folder its lease names.
    const cwd = opts.cwd ?? null;
    const own = pluginLaunch(pluginId, workspace.id, cwd);
    const reply = await deps.lease("place" in opts ? projectLaunch(pluginId, workspace.id, cwd, opts.place) : own);
    if (reply.kind !== "answered") throw new Error(noAnswerText(reply));
    if (reply.answer.kind === "refused") throw new Error(refusalText(reply.answer.refusal));
    if (reply.answer.kind !== "leased") throw new Error(`the lifecycle answered a launch lease with "${reply.answer.kind}"`);
    return deps.open(
      { ...(opts.service && { service: { ...opts.service, plugin: pluginId } }),
        command: opts.command ?? null, args: opts.args ?? [], env: opts.env ?? [], cwd, cols: opts.cols, rows: opts.rows, mode },
      reply.answer.permit,
      own.owner,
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
      const expected = opts.expectedWorkspace;
      if (expected && (expected.id !== workspace.id || expected.instance !== workspace.instance)) {
        throw new Error(terminalWorkspaceChanged);
      }
      const pending = { workspace: workspace.id, forgotten: false };
      opening.add(pending);
      let session: Session;
      try {
        await deps.claimed();
        if (pending.forgotten) throw new Error("workspace closed before terminal launch");
        session = await launch(pluginId, workspace, opts, "pane", (event) => {
          if (event.type === "exit") onExit(event.code);
        });
      } finally {
        opening.delete(pending);
      }
      const id = String(session.id);
      let closing: Promise<void> | null = null;
      // Kept until its close ends, whoever began it: a release of its
      // workspace waits for that end, not for its start.
      const terminal: PluginTerminal = {
        pluginId,
        workspace,
        session: session.id,
        closing: false,
        close: () =>
          (closing ??= (async () => {
            terminal.closing = true;
            releaseView?.(session.id);
            try {
              await session.stop().catch((thrown: unknown) => {
                // Usually "already gone": nothing is left to stop.
                log.debug("web:plugin", `${pluginId}: stopping terminal ${id} failed: ${errorMessage(thrown)}`);
              });
              await session.release();
            } finally {
              terminals.delete(id);
            }
          })()),
      };
      terminals.set(id, terminal);
      // Its workspace was forgotten while it opened: it goes as if it had
      // been there, and the plugin's handle is spent.
      if (pending.forgotten) await terminal.close();
      return { id, stop: () => session.stop().then(() => {}), close: terminal.close };
    },
    async releaseWorkspace(workspace) {
      for (const pending of opening) if (pending.workspace === workspace) pending.forgotten = true;
      const kept = [...terminals.values()].filter((terminal) => terminal.workspace.id === workspace);
      const closed = await Promise.allSettled(kept.map((terminal) => terminal.close()));
      const failed = closed.find((result): result is PromiseRejectedResult => result.status === "rejected");
      if (failed) throw new Error(errorMessage(failed.reason));
      return kept.length > 0;
    },
    terminalOf(pluginId, terminal, workspace) {
      const kept = terminals.get(terminal);
      if (workspace !== undefined && kept?.workspace.instance !== workspace) return null;
      return kept?.pluginId === pluginId && !kept.closing ? kept.session : null;
    },
    ownerOf(session) {
      const kept = terminals.get(String(session));
      return kept ? { pluginId: kept.pluginId, workspace: kept.workspace.id } : null;
    },
  };
}
