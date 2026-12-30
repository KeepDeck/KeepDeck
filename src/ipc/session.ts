import { Channel, invoke } from "@tauri-apps/api/core";
import { bytesFromBase64 } from "../domain/terminal/base64";
import type { LaunchOwner } from "./generated/lifecycle/LaunchOwner";
import type { PermitId } from "./generated/lifecycle/PermitId";
import type { SessionId } from "./generated/lifecycle/SessionId";
import type { SessionEvent as WireSessionEvent } from "./generated/pty/SessionEvent";
import type { SessionMode } from "./generated/pty/SessionMode";
import type { SpawnSpec } from "./generated/pty/SpawnSpec";
import type { Stopped } from "./generated/pty/Stopped";
import type { Released } from "./generated/terminal/Released";
import type { McpServerBody } from "../domain/mcp";

export type { Stopped };

export function servicePreparation(plugin: string, handoff: string, begin: boolean): Promise<void> {
  return invoke("pty_service_preparation", { plugin, handoff, begin });
}

/** An event of a live session, as the page uses it. */
export type SessionEvent =
  | { type: "output"; bytes: Uint8Array }
  | { type: "exit"; success: boolean; code: number | null };

/** The one place a wire event turns into the page's: output crosses as
 * base64 (as a JSON array of numbers every terminal byte cost the page 13–18
 * bytes of garbage, and a large chunk overflowed into a queue in the core
 * with no bound — see `OUTPUT_MESSAGE_BYTES` in the PTY feature's delivery),
 * and is decoded here, once, so no consumer converts bytes itself. */
function fromWire(event: WireSessionEvent): SessionEvent {
  return event.type === "output"
    ? { type: "output", bytes: bytesFromBase64(event.data) }
    : event;
}

export interface SpawnOptions {
  library?: Array<McpServerBody & { name: string; workspace?: string }>;
  service?: SpawnSpec["service"];
  /** Program to run; omit/null to use the user's shell. */
  command?: string | null;
  args?: string[];
  /** Extra environment on top of the inherited one (the [F7]/[F8] session
   * identity plan: the KEEPDECK_BRIDGE var, reporter activation). */
  env?: [string, string][];
  /** Env pairs applied only when the key is NOT already inherited — a
   * user-owned variable beats a default (mirrors PtySpec.env_defaults). */
  envDefaults?: [string, string][];
  cwd?: string | null;
  cols: number;
  rows: number;
  /** The pane's secret: whoever names it from this terminal speaks for the
   * pane. None for a session that is no pane's. */
  secret?: string;
  /** Where its output goes, for its life — named by whoever opens it: the
   * app's terminal core (`pane`), or the raw bytes to the page (`bytes`). */
  mode: SessionMode;
  /** The model the start command asked for. */
  modelChoice?: SpawnSpec["modelChoice"];
  /** The model the plan says it carries. */
  modelDelivery?: SpawnSpec["modelDelivery"];
}

/** A live session of the sessions machine. */
export interface Session {
  readonly id: SessionId;
  write(data: string): Promise<void>;
  resize(cols: number, rows: number): Promise<void>;
  /** Stop this exact session; answers once it is over. */
  stop(): Promise<Stopped>;
  /** Free this session's terminal — its screen and its history — once the
   * pane that held it is let go; answers what was freed. One of the two ways
   * a terminal's history goes, the end of the page life that opened it the
   * other: its program's exit frees nothing. */
  release(): Promise<Released>;
}

const encoder = new TextEncoder();

/**
 * Start a session through the spawn door: `permit` is the launch lease the
 * machine granted `owner`, spent by the door's admission — refused, nothing
 * starts and this rejects. The session's events arrive over a channel of its
 * own, so panes never share an event bus: a Bytes session's output and then
 * its exit, a Pane session's exit alone.
 */
export async function openSession(
  opts: SpawnOptions,
  permit: PermitId,
  owner: LaunchOwner,
  onEvent: (event: SessionEvent) => void,
): Promise<Session> {
  const channel = new Channel<WireSessionEvent>();
  channel.onmessage = (event) => onEvent(fromWire(event));
  const spec: SpawnSpec = {
    ...(opts.service && { service: opts.service }),
    command: opts.command ?? null,
    args: opts.args ?? [],
    env: opts.env ?? [],
    envDefaults: opts.envDefaults ?? [],
    cwd: opts.cwd ?? null,
    cols: opts.cols,
    rows: opts.rows,
    ...(opts.secret !== undefined && { secret: opts.secret }),
    mode: opts.mode,
    ...(opts.modelChoice && { modelChoice: opts.modelChoice }),
    ...(opts.modelDelivery && { modelDelivery: opts.modelDelivery }),
  };
  const id = await invoke<SessionId>("pty_open", {
    spec, permit, owner, onEvent: channel, ...(opts.library && { library: opts.library }),
  });
  return {
    id,
    write: (data) => invoke("pty_write", { id, data: Array.from(encoder.encode(data)) }),
    resize: (cols, rows) => invoke("pty_resize", { id, cols, rows }),
    stop: () => invoke<Stopped>("pty_stop", { id }),
    release: () => invoke<Released>("pty_release", { session: id }),
  };
}
