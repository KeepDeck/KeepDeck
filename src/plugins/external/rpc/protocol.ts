import type { PluginManifest, ViewFacts } from "@keepdeck/plugin-api";

/**
 * The wire format of the external tier's plugin bridge — the ONE vocabulary
 * both ends speak. The host embeds this module directly; the guest package
 * re-exports it (`@keepdeck/plugin-guest` → `./protocol.ts`), so there is a
 * single source of truth for the shapes that cross the postMessage seam.
 *
 * Two rules keep it honest:
 *
 * 1. **Dependency-free.** The only import is a TYPE (`PluginManifest`), erased
 *    at build time — nothing here pulls host code into a plugin bundle. The
 *    module is a description of bytes, not behaviour.
 * 2. **Structured-clone-safe.** Every field is plain data: strings, numbers,
 *    arrays, records. Callbacks never cross the wire — the two callback shapes
 *    the contract has (subscriptions, session spawn) are modelled as `event`
 *    pushes, and typed arrays are carried as `number[]` for predictable cloning
 *    across the two iframe realms (a Uint8Array survives structured clone, but
 *    a plain array is the lowest-common-denominator the host and guest agree on
 *    without depending on either realm's ArrayBuffer identity).
 *
 * Directionality is encoded in the two union types, not merely documented, so a
 * mis-sent message is a type error at the send site.
 */

// --------------------------------------------------------------- guest → host

/** A method invocation on the host's real `PluginContext`. `path` is a dot-path
 * into the context surface (`"storage.workspace.get"`, `"log.info"`,
 * `"services.sessions.spawn"`); `args` are the leading positional arguments,
 * with any callback position modelled separately (see the module docs). Each
 * call carries a monotonic `id` the host echoes back on its `result`. */
export interface RpcCall {
  kind: "call";
  id: number;
  path: string;
  args: unknown[];
}

/** The guest has loaded its logic bundle and is ready to receive the manifest.
 * Sent once, before anything else. */
export interface RpcReady {
  kind: "ready";
  apiVersion: number;
}

/** The plugin's `activate` completed. Sent after every registration call the
 * plugin made, so by the time the host sees this its registries are populated
 * (postMessage preserves order). */
export interface RpcActivated {
  kind: "activated";
}

/** The plugin's `activate` threw (or rejected). Carries the one-line reason. */
export interface RpcFailed {
  kind: "failed";
  error: string;
}

export type GuestToHostMessage = RpcCall | RpcReady | RpcActivated | RpcFailed;

// --------------------------------------------------------------- host → guest

/** The reply to one `RpcCall`, keyed by the same `id`. Success carries the
 * awaited return value; failure carries a one-line message (an unknown `path`,
 * a throwing member, or the bridge being disposed mid-flight) — the host never
 * lets a plugin call crash it, it answers with `ok:false`. A failure whose
 * error carried a string `code` (a speech error's kind) carries it too, so the
 * guest's rejection has the same `code` an in-process plugin would see. */
export type RpcResult =
  | { kind: "result"; id: number; ok: true; value: unknown }
  | { kind: "result"; id: number; ok: false; error: string; code?: string };

/** A host-initiated push on a named channel — the wire form of every callback
 * the guest registered. `payload` is the serialized event body (see the channel
 * builders below for the shapes). */
export interface RpcEvent {
  kind: "event";
  channel: string;
  payload: unknown;
}

/** The host hands the guest its validated manifest. The guest builds its
 * context from it and runs `activate`; `ctx.manifest` on the guest side is this
 * value, mirroring how the built-in tier passes the manifest to its context. */
export interface RpcInit {
  kind: "init";
  apiVersion: number;
  manifest: PluginManifest;
}

/** One transferred state port per logical view instance. No RPC on that port. */
export interface RpcView {
  kind: "view";
}

export type HostToGuestMessage = RpcResult | RpcEvent | RpcInit | RpcView;

export function speechLevelChannel(id: number): string {
  return `speech:${id}`;
}

// ------------------------------------------------------------------ channels

/**
 * The well-known static push channels. The deck-event and settings channels are
 * fixed strings; session and action channels are parameterised by id (see the
 * builders) because a plugin holds many of each at once.
 */
export type EventChannel =
  | "workspaceClosed"
  | "paneSelected"
  | "deckChanged"
  | "settingsChanged"
  | `session:${string}`
  | `action:${string}`
  | `fswatch:${string}`
  | `download:${string}`
  | `hook:${string}`
  | `history:${string}`
  | `livesessions:${string}`
  | `open:${string}`;

/** The three deck-lifecycle channels a guest may subscribe to by name via
 * `events.subscribe`. Kept as a value so the host can validate an incoming
 * channel name instead of trusting the guest. */
export const DECK_EVENT_CHANNELS = [
  "workspaceClosed",
  "paneSelected",
  "deckChanged",
] as const;

export type DeckEventChannel = (typeof DECK_EVENT_CHANNELS)[number];

/** The push channel for one live session's events (`output`/`exit`). The guest
 * learns the id from the `spawn` result, then routes this channel back to the
 * caller's `onEvent`. */
export function sessionChannel(sessionId: string): `session:${string}` {
  return `session:${sessionId}`;
}

/** The push channel for one action's `run` firing. The host cannot send the
 * plugin's callback across the wire, so it registers a contribution whose
 * `run()` pushes this channel; the guest fans it back out to the real callback.
 * `kind` distinguishes the two action surfaces that share an id namespace. */
export function actionChannel(
  kind: "topBar" | "pane",
  id: string,
): `action:${string}` {
  return `action:${kind}:${id}`;
}

/** The push channel for one directory watch's change signal. The guest mints
 * the id, the host pushes this channel (empty payload) on each change. */
export function fswatchChannel(id: number): `fswatch:${string}` {
  return `fswatch:${id}`;
}

export function downloadChannel(id: string): `download:${string}` {
  return `download:${id}`;
}

/** The push channel for ONE agent-hook invocation (host→guest). The host
 * mints the id and pushes a `WireHookCall`; the guest runs the plugin's hook
 * and answers with an `agents.hookResult` call carrying the same id. */
export function hookChannel(id: number): `hook:${string}` {
  return `hook:${id}`;
}

/** The push channel for ONE agent-history invocation (host→guest). */
export function historyChannel(id: number): `history:${string}` {
  return `history:${id}`;
}

/** The push channel for ONE live-sessions query (host→guest) — its own
 * channel, deliberately NOT the history one: the closed union of history
 * method names is a promise every guest understands each name, and a
 * live-registry question (about processes, not the store) must not lean
 * on it. */
export function livesessionsChannel(id: number): `livesessions:${string}` {
  return `livesessions:${id}`;
}

/** The push channel for ONE file-open invocation (host→guest) — the same
 * request/response shape as agent hooks. The host mints the id and pushes a
 * `WireOpenCall`; the guest runs the plugin's handler and answers with an
 * `openers.openResult` call carrying the same id. */
export function openChannel(id: number): `open:${string}` {
  return `open:${id}`;
}

// ------------------------------------------------------------- session bodies

/** The wire form of a `PluginSessionEvent`. `output.bytes` is a `number[]`, not
 * a `Uint8Array`: the guest re-hydrates it before the plugin's `onEvent` sees
 * it, so the typed-array shape never has to survive the realm crossing. */
export type WireSessionEvent =
  | { type: "output"; bytes: number[] }
  | { type: "exit"; code: number | null };

// ---------------------------------------------------------------- hook bodies

/** The serializable half of a `SpawnPlanOutput` — what an agent hook mutates
 * across the wire. */
export interface WireSpawnPlanOutput {
  command: string | null;
  args: string[];
  env: [string, string][];
  /** Env pairs applied only when not already inherited — a guest hook's
   * additions must survive the copy-back. */
  envDefaults?: [string, string][];
  /** The plan starts its CLI in YOLO. */
  yolo?: boolean;
  /** A fork plan's scaffolding for the host to remove. */
  discard?: { onceStarted?: string[]; ifNeverStarted?: string[] };
}

/** The payload of one `hook:<id>` push: which agent, which hook, and the
 * input/output pair (both plain data — the mutate-in-place contract crosses
 * the wire as "send both, return the mutated output"). */
/** What `arm.plan` fills: the cwd plantings, plain data. */
export interface WireArmOutput {
  cwd: (
    | { kind: "file"; path: string; content: string }
    | { kind: "symlink"; path: string; target: string }
  )[];
}

export interface WireHookCall {
  agentId: string;
  hook: string;
  input: unknown;
  /** A plan's output for the plan hooks, the plantings for `arm.plan`. */
  output: WireSpawnPlanOutput | WireArmOutput;
}

/** One read-only call into an external agent's session history provider.
 * The method names are a CLOSED union: the guest dispatches by name, so
 * a name here is a promise every guest understands — `listing` joined
 * only when capability negotiation (the `hasListing` registration flag)
 * started shipping, and old guests must never be asked for it.
 * `transcriptPage` joined the same way, behind `hasTranscriptPage`: a
 * negotiated name is the ONLY kind that may be added here, because an
 * unnegotiated one would be asked of guests that throw on it. */
export interface WireAgentHistoryCall {
  agentId: string;
  method:
    | "list"
    | "listing"
    | "describe"
    | "content"
    | "transcript"
    | "transcriptPage";
  args: unknown[];
}

/** One live-sessions query into an external agent (host→guest) — which of
 * the agent's sessions are held by an outside process RIGHT NOW. */
export interface WireAgentLiveSessionsCall {
  agentId: string;
}

// ---------------------------------------------------------------- open bodies

/** The payload of one `open:<id>` push: which of the plugin's file-open
 * handlers, and the request it must answer (already plain data — a
 * `FileOpenRequest` is serializable by contract). */
export interface WireOpenCall {
  handlerId: string;
  request: { path: string };
}

// A document proves it received this load's challenge by returning a fresh
// port. Only the host knows which instance that port belongs to.
export interface ViewChallenge {
  kind: "kd-view";
  apiVersion: number;
  nonce: string;
}

export interface ViewReady extends ViewChallenge {
  url: string;
}

// The only document → host payload is a JSON string. It cannot name a
// destination, invoke RPC, or carry transferables. The host relays it to
// this instance's logic port, in order with restore requests.
export type ViewStateRequest =
  | { kind: "restore"; nonce: string }
  | { kind: "dispose" }
  | string;
export interface ViewStateReply {
  nonce: string;
  state: string | null;
}

export type ViewDelivery =
  | { kind: "init"; facts: ViewFacts; state: string | null }
  | { kind: "update"; facts: ViewFacts };
