import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { BridgeReport } from "./bridgeReport";

/**
 * Session-binding events ([F7]/[F8] session identity v2). A pane's own agent
 * process reports its session id through the CLI bridge (hook/plugin armed
 * at spawn via the `KEEPDECK_BRIDGE` env var); the Rust route parses the
 * envelope and emits this event. The constant mirrors `SESSION_BOUND_EVENT`
 * in src-tauri/src/bridge/wire.rs.
 */
export const SESSION_BOUND_EVENT = "deck://session/bound";

/** Mirrors the Rust `SessionBound` (camelCase). The bridge's door has judged
 * where it comes from — the pane's terminal and its bridge secret — which
 * proves the reporter runs somewhere under this pane, NOT that it is the
 * pane's own agent session: the fields below are what the deck judges that
 * by. */
export interface SessionBound {
  paneId: string;
  /** PTY verified by the bridge. Absent for older events and file tails. */
  terminalId?: number;
  sessionId: string;
  /** The session's transcript/rollout file when the reporter knows it —
   * what the codex usage tailer follows. */
  transcriptPath?: string;
  /** Which CLI reported this, as its arming site named it. Guaranteed by the
   * bridge, which refuses an unsigned binding the same way it refuses one on
   * the opaque channels. */
  agent: string;
  /** The CLI's own word for why the session started, verbatim — each agent's
   * normalizer maps its own vocabulary. */
  source?: string;
  /** Which PROCESS reported it, as its envelope names it — opaque, and only
   * ever compared for equality. The bridge's door has checked that the named
   * process belongs to the sender's own terminal, so a daemon's worker naming
   * itself never gets here; within that terminal it is the sender's word,
   * which tells the pane's agent from a nested run of it naming itself.
   * Absent when the reporter cannot name its own process. */
  reporter?: string;
  /** What the reporter added about the session, string values only, for the
   * agent's own binding contribution. Absent when it added none. */
  facts?: Record<string, string>;
}

/**
 * Session unbindings: the pane's agent left its conversation for none at all
 * — opencode's `/new` waits on the home screen until the first prompt mints
 * the next one. Passed through like any pane report (correlation, agent and
 * reporter process in the payload). Mirrors `SESSION_UNBOUND_EVENT` in
 * src-tauri/src/bridge/wire.rs.
 */
export const SESSION_UNBOUND_EVENT = "deck://session/unbound";

/** Subscribe to session unbindings; resolves to the unlisten function. */
export function onSessionUnbound(
  handler: (report: BridgeReport) => void,
): Promise<() => void> {
  return listen<BridgeReport>(
    SESSION_UNBOUND_EVENT,
    (event) => handler(event.payload),
  );
}

/** Subscribe to session bindings; resolves to the unlisten function. */
export function onSessionBound(
  handler: (bound: SessionBound) => void,
): Promise<() => void> {
  return listen<SessionBound>(SESSION_BOUND_EVENT, (event) =>
    handler(event.payload),
  );
}

/** The per-install spawn-plan context (mirrors the Rust `SpawnContextDto`):
 * this run's bridge inbox and the socket its door answers on, resolved once
 * at boot. */
export interface SpawnContextDto {
  /** This run's bridge inbox; "" = unavailable. */
  bridgeDir: string;
  /** Where its door answers, whole; "" = unavailable. */
  bridgeSocket: string;
}

export function spawnContext(): Promise<SpawnContextDto> {
  return invoke("session_spawn_context");
}

/**
 * The inbox this pane's reporters own, created before the agent starts.
 *
 * One directory per pane rather than one per run. It buys no secrecy — panes
 * run as the same user and can read each other's files whatever the layout —
 * but it makes an ANSWER addressed by pane: the deck decides whose directory
 * a reply lands in, so an envelope naming somebody else's correlation
 * reaches nobody. It also keeps one agent's stray glob out of another's mail.
 */
export function paneBridgeDir(paneId: string): Promise<string> {
  return invoke("bridge_pane_dir", { pane: paneId });
}
