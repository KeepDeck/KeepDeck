import { isJsonRecord } from "../json.ts";
import armCaps from "./armCaps.json" with { type: "json" };
import { hasUnsafeText } from "../manifest/text.ts";
import type { Disposable } from "./disposable.ts";
import type { WorkspaceRef } from "./snapshots.ts";
import type { AgentStatus } from "./status.ts";
import type { AgentUsage } from "./usage.ts";

/**
 * Agent contributions — teaching KeepDeck a CLI agent. Static identity is
 * data; the CLI-specific logic lives in hooks the host calls at lifecycle
 * points, with serializable input/output mutated in place (the opencode
 * model). Serializable I/O is what lets the same hook run in-process or
 * across the external tier's RPC boundary.
 */
export interface PluginAgents {
  register(agent: AgentContribution): Disposable;
}

export interface AgentContribution {
  id: string;
  label: string;
  /** The agent's brand mark, shown wherever the host names the agent. */
  icon?: AgentIcon;
  /** How to find the CLI on this machine. When the manifest declares the
   * agent's `bin` statically (contributes.agents[].bin), this must match it
   * exactly — the host's availability gate reads the declaration before any
   * plugin code runs and rejects a drift at registration. */
  detect: { bin: string };
  hooks: AgentHooks;
  /** How to read this agent's usage (limits, tokens, context) — see
   * `context/usage.ts`. Absent = the agent reports no usage. */
  usage?: AgentUsage;
  /** How to read this agent's turn lifecycle (working / waiting / done /
   * failed) — see `context/status.ts`. Absent = the agent reports no
   * status and its pane shows none. */
  status?: AgentStatus;
  /** API 106. How to read what this agent's conversations run on. For
   * built-in plugins only. Absent = the agent does not say. */
  model?: AgentModel;
  /** How to read this agent's session bindings, where its words differ from
   * the shared ones. Absent = the shared reading. */
  binding?: AgentBinding;
  /** What this agent's in-process companion takes over once it announces
   * itself from the pane's own process — absent when the agent has
   * none. */
  companion?: AgentCompanion;
  /** How the host shows this agent where its CLI's habits matter:
   * decoration on its terminal titles, words for its own failure codes, its
   * colour in charts. Absent = the generic presentation. */
  presentation?: AgentPresentation;
  /** Read-only discovery over this agent's session store ([F8] browser).
   * Absent = the agent's sessions don't appear in the global search. */
  history?: AgentHistory;
  /** Which of this agent's sessions are LIVE right now — held by a process
   * (an interactive run elsewhere, a background agent owned by the CLI's
   * daemon), not by one of our panes. A snapshot, not a watch: the host
   * asks before acting on a resume refusal and when a picker opens.
   *
   * The QUESTION here is about live processes, not about the store — which
   * is why this is a sibling of `usage`/`status`/`history` and not a
   * history method. Absent = the agent cannot say, and a refused resume
   * keeps its old meaning. */
  liveSessions?: AgentLiveSessions;
}

/** Static presentation data — values the host reads, never code. */
export interface AgentPresentation {
  /** Glyphs the CLI puts at the start of its terminal titles as decoration
   * (each followed by whitespace). The host strips one from the pane's
   * title; another agent's leading glyph is left alone. */
  oscLeadingGlyphs?: readonly string[];
  /** Words for this CLI's own failure codes, beside the shared ones the host
   * already names (rate limits, overload, authentication). An unnamed code
   * is shown as `Failed: <code>`. */
  failureLabels?: Readonly<Record<string, string>>;
  /** This agent's series colour in usage charts, `#RRGGBB`. Without one the
   * host gives it a spare colour. */
  chartColor?: string;
}

/** The limits a presentation must keep: it is shown as it is, so it must be
 * small, plain text, and a colour the charts can draw. */
const PRESENTATION_TEXT_MAX = 64;
const CHART_COLOR = /^#[0-9a-fA-F]{6}$/;

/** Whether `value` is a well-formed presentation — what the host checks on
 * every agent registration, in-process or across the external tier. */
export function isAgentPresentation(value: unknown): value is AgentPresentation {
  if (!isJsonRecord(value)) return false;
  const { oscLeadingGlyphs, failureLabels, chartColor } = value;
  const shortText = (text: unknown) =>
    typeof text === "string" &&
    text.length > 0 &&
    text.length <= PRESENTATION_TEXT_MAX &&
    !hasUnsafeText(text);
  if (oscLeadingGlyphs !== undefined && !(Array.isArray(oscLeadingGlyphs) && oscLeadingGlyphs.every(shortText)))
    return false;
  if (
    failureLabels !== undefined &&
    !(isJsonRecord(failureLabels) && Object.entries(failureLabels).every(([code, label]) => shortText(code) && shortText(label)))
  )
    return false;
  return chartColor === undefined || (typeof chartColor === "string" && CHART_COLOR.test(chartColor));
}

/** One session binding as the agent's reporter stated it. */
export interface AgentBindingReport {
  /** The CLI's own word for why the session started, verbatim. */
  source?: string;
  /** What the reporter added about the session, string values only — what
   * the CLI recorded about who created it, for instance. Empty when it added
   * nothing. */
  facts: Readonly<Record<string, string>>;
}

/**
 * The one judgement about a binding only the agent can make.
 *
 * A second FRESH session from the pane's own, already bound process is
 * refused by default: for claude that is an in-process teammate, a full
 * session of its own the user is not having. Some CLIs report their `/new`
 * the same way — a fresh start, from the same process — and have no such
 * teammates. Only the agent knows which one it is looking at.
 */
export interface AgentBinding {
  /** The CLI's words for a session that CONTINUES the pane's conversation
   * (resumed, cleared, compacted, forked…) rather than starting one (API
   * 70). A word not listed — or none at all — reads as a fresh start, the
   * strict side: an unknown word can never overwrite a pane's identity. */
  swapSources?: readonly string[];
  /** Whether this fresh session, from the pane's own process, is the user
   * starting a new conversation. Asked only for that case; the process rules
   * are never the agent's to waive. Absent means not. */
  restartsConversation?(report: AgentBindingReport): boolean;
}

/** Where a pane's agent should run. Absent = the pane's own machine (local),
 *  the behavior every pane had before remote. The host sets this from the
 *  pane's recorded target; a plugin's `spawn.plan` reads it to emit the
 *  agent's remote-client argv. */
export type SpawnTarget = {
  kind: "nativeServer";
  /** The agent-server endpoint the local thin-client attaches to (e.g.
   *  `ws://127.0.0.1:4500` for codex app-server, reached over an SSH tunnel
   *  the host owns). */
  endpoint: string;
};

/** A brand mark as bare SVG path data — data, never markup, so a plugin
 * cannot inject live SVG/HTML into the host chrome, and the icon crosses the
 * external tier's RPC boundary as plain JSON. Multi-tone artwork (e.g. the
 * official OpenCode frame + block cursor) is a stack of layers. */
export interface AgentIcon {
  /** Coordinate space every layer is drawn in, e.g. `"0 0 24 24"`. */
  viewBox: string;
  /** Filled shapes, painted in order; single-color marks are one layer. */
  paths: AgentIconPath[];
}

/** One filled layer of a brand mark. */
export interface AgentIconPath {
  /** Path data; multiple subpaths are filled as one shape. */
  d: string;
  /** This layer's fill; omit to inherit the surrounding text color. */
  color?: string;
  /** Fill rule the artwork was authored for; omit for SVG's default nonzero. */
  fillRule?: "evenodd";
}

/** API 105. A model and, when it has levels, an effort. Ids are the CLI's own. */
export interface ModelChoice {
  id: string;
  effort?: string;
}

/** API 106. What an agent says one of its conversations runs on now. */
export interface AgentModel {
  /** Read one report of the agent, as its reporter sent it. Null when it
   * names no model or no conversation. `sessionId` is the CLI's own id of the
   * conversation. The pair is whole: an effort the report does not give is
   * left out, never taken from an earlier one. The host asks about each live
   * report of a main conversation, whatever `usage` makes of it. It keeps the
   * answer with the conversation and hands it to the next resume or fork as
   * `lastModel`. */
  normalize(report: unknown): { sessionId: string; choice: ModelChoice } | null;
}

/** API 105. One level a model can run at. */
export interface ModelEffort {
  id: string;
  label: string;
  /** What the level does, in the CLI's own words. */
  description?: string;
}

/** API 105. One model the CLI offers. */
export interface ModelRow {
  id: string;
  label: string;
  /** Shown beside the label. */
  version?: string;
  /** API 106. What the model is for, in the CLI's own words. */
  description?: string;
  /** What an alias stands for now, when the CLI says it. */
  resolvedId?: string;
  /** Empty: this model has no levels. */
  efforts: readonly ModelEffort[];
  /** The id of one of `efforts`. */
  defaultEffort?: string;
}

/** API 105. What `models.list` answers. */
export interface ModelCatalog {
  models: readonly ModelRow[];
  /** The id of the row the CLI starts on when nothing is chosen. */
  defaultId?: string;
}

/** How much of a CLI's list is taken: far past any real one. */
const MODELS_MAX = 1000;
const EFFORTS_MAX = 32;
const MODEL_TEXT_MAX = 256;

/**
 * API 105. A `models.list` answer rebuilt from its known fields, or null when
 * it is malformed: the host's one rule for every plugin's list. A CLI may hand
 * back whole records with keys in them, so nothing else is carried on.
 */
export function readModelCatalog(value: unknown): ModelCatalog | null {
  if (!isJsonRecord(value)) return null;
  const models = readRows(value.models, MODELS_MAX, readModelRow);
  const { defaultId } = value;
  if (!models || !isModelText(defaultId, models)) return null;
  return { models, ...(defaultId !== undefined && { defaultId }) };
}

function readModelRow(row: Record<string, unknown>): ModelRow | null {
  const { id, label, version, description, resolvedId, defaultEffort } = row;
  const efforts = readRows(row.efforts, EFFORTS_MAX, readModelEffort);
  if (!isModelName(id) || !isModelName(label) || !efforts) return null;
  if (!isModelText(version) || !isModelText(resolvedId) || !isModelText(defaultEffort, efforts)) return null;
  return {
    id,
    label,
    ...(version !== undefined && { version }),
    ...(isModelName(description) && { description }),
    ...(resolvedId !== undefined && { resolvedId }),
    efforts,
    ...(defaultEffort !== undefined && { defaultEffort }),
  };
}

/** A description that cannot be shown is left out, a model's too: the row is
 * as good without it. */
function readModelEffort({ id, label, description }: Record<string, unknown>): ModelEffort | null {
  if (!isModelName(id) || !isModelName(label)) return null;
  return { id, label, ...(isModelName(description) && { description }) };
}

/** Every row read, or null when one is malformed or two share an id. */
function readRows<T extends { id: string }>(
  value: unknown,
  max: number,
  read: (row: Record<string, unknown>) => T | null,
): T[] | null {
  if (!Array.isArray(value) || value.length > max) return null;
  const rows = new Map<string, T>();
  for (const item of value) {
    const row = isJsonRecord(item) ? read(item) : null;
    if (!row || rows.has(row.id)) return null;
    rows.set(row.id, row);
  }
  return [...rows.values()];
}

function isModelName(value: unknown): value is string {
  return typeof value === "string" && value !== "" && value.length <= MODEL_TEXT_MAX;
}

/** An optional text; one that names a row must name one of `rows`. */
function isModelText(value: unknown, rows?: readonly { id: string }[]): value is string | undefined {
  if (value === undefined) return true;
  if (typeof value !== "string" || value.length > MODEL_TEXT_MAX) return false;
  return !rows || rows.some((row) => row.id === value);
}

/** API 105. Where the models are asked for: a CLI can offer others in another
 * directory or release. */
export interface ModelCatalogInput {
  workspace: WorkspaceRef;
  cwd: string;
  /** As in {@link SpawnPlanInput.cliVersion}. */
  cliVersion?: string;
}

/** API 105. A plan's word that it carries the choice.
 * "process": the arguments or environment of this plan carry the choice.
 * "native": the plugin's native adapter applies it and confirms it itself. */
export interface ModelDelivery {
  choice: ModelChoice;
  via: "process" | "native";
}

export interface AgentHooks {
  /** For built-ins with service.connect, check local launch
   * requirements before any spawn, resume or fork hook can change a store.
   * Reject with the reason to show on the pane. */
  "service.validate"?(input: SpawnPlanInput): Promise<void>;
  /** Built-ins only. Connects a local launch, YOLO or not, to a service.
   * Called after preparing the terminal's tools and skills. KeepDeck calls
   * must originate in the client PTY or be verified by the built-in’s native
   * adapter. Null starts the terminal directly, for a CLI version that has no
   * client for a service. A rejection stops the launch. Explicit remote
   * targets bypass both service hooks. */
  "service.connect"?(
    input: SpawnPlanInput,
    direct: Readonly<SpawnPlanOutput>,
  ): Promise<SharedClientPlan | null>;
  /** Fill in how THIS CLI spawns for a pane: args, env, config injection. */
  "spawn.plan"?(
    input: SpawnPlanInput,
    output: SpawnPlanOutput,
  ): void | Promise<void>;
  /** Fill in how to resume a recorded session in a revived pane. */
  "resume.plan"?(
    input: ResumePlanInput,
    output: SpawnPlanOutput,
  ): void | Promise<void>;
  /** Fork the recorded session into `input.cwd` (the TARGET directory): a
   * NEW conversation copy — the original stays resumable where it was. The
   * hook performs its store surgery first (via the plugin's declared
   * `fsWrite`/`exec` capabilities), then fills how the forked session
   * spawns. Rejecting (throwing) must leave the store untouched. */
  "fork.plan"?(
    input: ForkPlanInput,
    output: SpawnPlanOutput,
  ): void | Promise<void>;
  /** The floor of a BARE launch: the arguments this CLI must still
   * carry when the host starts it without a plan — because `spawn.plan`
   * threw, or because an external plugin's plan named a program its `exec`
   * capability does not cover and the host clamped it to the agent's own
   * binary. The host reads only `output.args` and `output.yolo`
   * ([`yoloFloor`] sets both). Its env and env defaults are dropped:
   * a bare launch runs that binary with nothing else of a plan and its bridge
   * unarmed, so no reporter of this plugin runs in it to read them. The hook
   * gets the same input the unused plan did, so a floor can depend on the
   * release (`cliVersion`). Keep it to what a launch cannot go without; a
   * floor that throws, or is absent, leaves the launch with no arguments at
   * all. */
  "bare.plan"?(
    input: SpawnPlanInput,
    output: SpawnPlanOutput,
  ): void | Promise<void>;
  /** What this CLI needs planted in the pane's cwd before it starts
   * — for a CLI whose only door for something is a place in the directory it
   * starts in. Called for every launch that produces a plan (a fresh spawn,
   * a resume or fork that succeeded, the bare launch), never for one that
   * threw, and never for a remote pane, whose agent's directory is on the
   * remote host. `output.cwd` is the COMPLETE set: what an earlier launch
   * planted and this one no longer declares is taken back. A hook that
   * throws leaves the earlier set in place.
   *
   * The host plants, and owns everything that makes planting in a user's
   * directory safe: nothing of the user's is written over or removed, a
   * symlink points only into this plugin's workspace directory or the plan's
   * `skills.dir`, git is kept blind to it, and it is taken back with the
   * worktree. A path it would not plant is said to the user with the agent's
   * name. */
  "arm.plan"?(
    input: SpawnPlanInput,
    output: SpawnArmOutput,
  ): void | Promise<void>;
  /** API 105. The models this CLI offers. Rejects when the list cannot be
   * read. An empty list is an answer, not an error. The reason of a rejection
   * goes to the log, so it must not carry the CLI's output. */
  "models.list"?(input: ModelCatalogInput): Promise<ModelCatalog>;
}

/** One thing a plugin wants in the pane's cwd. `path` is relative
 * to the cwd and stays inside it. */
export type CwdArm =
  /** A file, written whole; KeepDeck's marker beside it claims it. */
  | { kind: "file"; path: string; content: string }
  /** A symlink to `target` — inside this plugin's workspace directory or the
   * plan's `skills.dir`, nowhere else. */
  | { kind: "symlink"; path: string; target: string };

/** What `arm.plan` fills: everything this plugin plants in this cwd. */
export interface SpawnArmOutput {
  cwd: CwdArm[];
}

/** How much one `arm.plan` may plant, in UTF-8 bytes: room for any
 * CLI's few config files and a link per shared skill (`ENTRIES_MAX`), and a bound on what a plugin's word writes into a
 * user's directory. The native engine plants the first `ENTRIES_MAX` entries
 * and refuses each one past them; a set over `TOTAL_CONTENT_MAX_BYTES` is
 * refused whole; one entry over its own cap is refused alone. An external
 * plugin's answer is bounded harder: one that does not fit
 * ({@link fitsArmCaps}) is no answer. Both sides read the numbers from
 * `armCaps.json`. */
export const ARM_CAPS: Readonly<typeof armCaps> = armCaps;

const utf8 = new TextEncoder();

/** Whether a whole `arm.plan` answer fits {@link ARM_CAPS}. */
export function fitsArmCaps(output: SpawnArmOutput): boolean {
  if (output.cwd.length > ARM_CAPS.ENTRIES_MAX) return false;
  let total = 0;
  for (const arm of output.cwd) {
    if (utf8.encode(arm.path).length > ARM_CAPS.PATH_MAX_BYTES) return false;
    if (arm.kind === "symlink") {
      if (utf8.encode(arm.target).length > ARM_CAPS.TARGET_MAX_BYTES) return false;
      continue;
    }
    const bytes = utf8.encode(arm.content).length;
    if (bytes > ARM_CAPS.CONTENT_MAX_BYTES) return false;
    total += bytes;
  }
  return total <= ARM_CAPS.TOTAL_CONTENT_MAX_BYTES;
}

export interface SpawnPlanInput {
  /** API 99. Complete, delimited instructions for this pane. Append to
   * the user's instructions only for this launch. Never write these to
   * a shared profile, service configuration or project file. */
  role?: string;
  /** API 105. The model to start on. Present only on a new local
   * conversation. Absent means the CLI's own settings. */
  modelChoice?: ModelChoice;
  /** Present for a managed local launch only. The native adapter
   * can open the conversation before the client enters its PTY. */
  serviceOperation?: { kind: "start" } | { kind: "resume" | "fork"; id: string };
  paneId: string;
  workspace: WorkspaceRef;
  cwd: string;
  branch?: string;
  /** The pane runs with permission prompts disabled: a supporting hook adds
   * its CLI's skip-permissions flag. */
  yolo?: boolean;
  /** The user's staged shared skills for this pane's workspace: a hook adds
   * its CLI's way of loading them. Absent when there is nothing to inject. */
  skills?: SpawnSkillsInput;
  /** The MCP servers this pane's agent should be given: a hook renders them
   * in its CLI's dialect. Absent when there is nothing to inject (the
   * KeepDeck transport is off, or the user's set is empty). */
  mcp?: SpawnMcpInput;
  /** Where the agent should run. Absence means local.
   * A supporting agent's `spawn.plan` reads `kind`/`endpoint`
   * to emit its remote-client argv. A non-remote agent ignores it. */
  target?: SpawnTarget;
  /** The version this agent's CLI prints for `--version` — the first dotted
   * number in its answer (`2.1.2` for `opencode v2.1.2`) — so a hook can
   * pick the flags its RELEASE accepts.
   * Asked anew for every launch, so a CLI swapped while the app runs is
   * launched as what it now is. Absent when it could not be asked or
   * answered. A hook reads absence as "the
   * release this plugin was written against". */
  cliVersion?: string;
}

/** One staged skill as text: its SKILL.md byte for byte, read — when
 * a plugin must — with this package's SKILL.md codec. The text is the SKILL.md
 * alone: a layout that carries the skills themselves, written from it, loses
 * every file beside it, so the part of a layout that carries them is built
 * from a copy of `SpawnSkillsInput.dir`. What is made from a skill's words (a
 * palette command's description) comes from here. */
export interface SpawnSkill {
  name: string;
  content: string;
}

/** The workspace's shared skills — staged under KeepDeck's own home
 * (absolute paths), never the user's dotfiles or repo.
 *
 * A plugin points a CLI that takes a skills directory at `dir`, and builds
 * any other layout its CLI reads in its own workspace directory
 * (`ctx.workspaces`), around a copy of `dir` (`fsWrite.copyDir`)
 * that carries each skill's references, scripts and other files. */
export interface SpawnSkillsInput {
  /** The bare standard layout: `<dir>/<name>/SKILL.md`. At its top it also
   * holds `VIEW_FINGERPRINT_FILE`, what the view holds in one line —
   * which `publishFiles` / `publishCopy` read to leave a copy as it is. */
  dir: string;
  /** The same skills as text, alphabetical by name. Never empty: with no
   * skill to hand out, `skills` itself is absent from the plan input. */
  skills: SpawnSkill[];
}

/** The MCP servers to declare to one spawning agent.
 *
 * A LIST, never one server: KeepDeck's own transport is the first member and
 * the user's library follows, so a hook RENDERS EACH — a dialect that
 * hardcodes one entry silently drops the rest.
 *
 * Two arms: a process the CLI spawns (`stdio`) and an endpoint it reaches
 * (`http`). A hook renders both through [`mapMcpServers`], which is what
 * makes a third arm a compile error in every dialect rather than a server
 * silently missing from one of them. */
export interface SpawnMcpInput {
  servers: McpServerSpec[];
}

/** One locally spawned (stdio) MCP server, as the host declares it. */
export interface McpStdioServerSpec {
  /** Host-managed library entry. A terminal plugin can use its own authenticated
   * deck socket, adding this server's name as params.library to deck/client. */
  libraryToolServer?: true;
  /** The key the CLI files this server under, and the prefix its tools carry
   * (`mcp__<name>__…`); constrained to `[A-Za-z0-9_-]`. */
  name: string;
  transport: "stdio";
  /** Opt in to sharing this server connection across panes. */
  shareConnection?: boolean;
  command: string;
  args: string[];
  /** Names of variables the server process must receive from the PANE's
   * environment, where the host has already set them. The ONLY way a server
   * is given a variable: a literal map written into the config would land on
   * argv for the CLIs that take their config there, where `ps` reads it.
   * Only the CLI that filters its children's environment (codex) has
   * anything to render; the others inherit and render nothing. */
  envPassthrough?: string[];
  /** KeepDeck's own server only: the socket it listens on, for a plugin that
   * speaks to it itself instead of having the CLI spawn `command`.
   * A renderer that does not use it renders the server like any other. */
  deckSocket?: McpDeckSocket;
}

/**
 * Where KeepDeck's own MCP server listens, and who a connection says it is.
 *
 * The socket speaks newline-delimited JSON-RPC. A connection opens with one
 * `{"jsonrpc":"2.0","method":"deck/client","params":{"token":<client>}}` line
 * naming its pane, and every request after it is answered on its own, with
 * no `initialize` needed. `client` is the pane secret that greeting names.
 * It stands nowhere in `args`: the spawned `command` reads the same secret
 * from the pane's environment, through the variable in `envPassthrough`.
 */
export interface McpDeckSocket {
  path: string;
  client?: string;
}

/** One remote (streamable http) MCP server, as the host declares it. */
export interface McpHttpServerSpec {
  name: string;
  transport: "http";
  /** Opt in to sharing this server connection across panes. */
  shareConnection?: boolean;
  url: string;
  /** Literal request headers. Not for secrets, for the reason `env` is not. */
  headers?: Record<string, string>;
  /** The variable in the pane's environment holding the bearer token. Sent as
   * `Authorization: Bearer …`, in whatever env-reference syntax the CLI
   * resolves itself (see [`mcpHttpHeaders`]) or through its native
   * token-from-env field; it wins over a literal `Authorization` header. */
  bearerTokenEnv?: string;
}

export type McpServerSpec = McpStdioServerSpec | McpHttpServerSpec;

/** KeepDeck's own server among a pane's: the one that names the socket it
 * listens on. For a plugin that reaches it another way than the rest. */
export function isDeckServer(
  server: McpServerSpec,
): server is McpStdioServerSpec & { deckSocket: McpDeckSocket } {
  return server.transport === "stdio" && server.deckSocket !== undefined;
}

/**
 * Render each injected server by transport, in order.
 *
 * The one place a CLI dialect fans out over transports: a renderer that has
 * not been taught an arm stops compiling here instead of quietly emitting a
 * config with the server missing.
 */
export function mapMcpServers<T>(
  servers: readonly McpServerSpec[],
  visit: {
    stdio(server: McpStdioServerSpec): T;
    http(server: McpHttpServerSpec): T;
  },
): T[] {
  return servers.map((server) => {
    switch (server.transport) {
      case "stdio":
        return visit.stdio(server);
      case "http":
        return visit.http(server);
      default: {
        const unsupported: never = server;
        throw new Error(
          `unsupported MCP transport: ${String((unsupported as { transport: unknown }).transport)}`,
        );
      }
    }
  });
}

/**
 * The headers a remote server is sent, with its bearer token folded in as
 * `Authorization` — spelled with `envRef`, the CLI's own syntax for "read
 * this from my environment", because the token's VALUE lives in the pane's
 * environment and never in a config. For a CLI with a native token-from-env
 * field the renderer uses that instead and passes only the literal headers.
 *
 * The bearer wins over a literal `Authorization` header: two spellings of one
 * credential would otherwise reach the CLI in whichever order the map keeps.
 * `undefined` when there is nothing to send, so a renderer can leave the key
 * out rather than emit an empty map.
 */
export function mcpHttpHeaders(
  server: Pick<McpHttpServerSpec, "headers" | "bearerTokenEnv">,
  envRef: (name: string) => string,
): Record<string, string> | undefined {
  const headers = {
    ...server.headers,
    ...(server.bearerTokenEnv
      ? { Authorization: `Bearer ${envRef(server.bearerTokenEnv)}` }
      : {}),
  };
  return Object.keys(headers).length > 0 ? headers : undefined;
}

export interface ResumePlanInput extends SpawnPlanInput {
  /** The recorded session to resume. */
  sessionId: string;
  /** API 105. The model and the effort this conversation last ran on, as
   * its `model.normalize` said. For a CLI that forgets part of it. Nobody
   * asked for it now: the plan reports no `modelDelivery`. */
  lastModel?: ModelChoice;
}

/** A cheap store enumeration entry — everything derivable WITHOUT opening
 * the session's content (ids ride in filenames/db rows). */
export interface AgentSessionStub {
  sessionId: string;
  /** Opaque per-plugin ref (usually the transcript path): the diff key the
   * host's incremental scan compares, and the handle for `describe`/
   * `content`/`transcriptPage`. */
  ref: string;
  /** Last-activity stamp (epoch ms) — with `size`, the change fingerprint. */
  mtime: number;
  size: number;
}

/** Why an answer is shorter than what exists. The measure is the domain's
 * own vocabulary — a file is measured in bytes, a conversation in turns —
 * so each kind carries ITS numbers, never one field repurposed across
 * domains. An ARRAY because one read can fall short two ways at once (a
 * loop that drops unreadable parts and then hits the size ceiling reports
 * both). NEVER empty: an empty array would be a second spelling of
 * "complete", and two spellings of one truth drift apart. Absent means no
 * shortfall — AT THE TYPE LEVEL. On the Facts field the same absence means
 * more (the reading may never have touched what it could have fallen short
 * of); that finer signature lives on the FIELD's comment — do not merge the
 * two wordings, the field's one is the load-bearing half. */
export type Shortfall =
  | { kind: "bytes"; size: number; readBytes: number }
  | { kind: "turns"; total: number; returned: number }
  | { kind: "parts"; unreadableParts: number }
  /** A store read the host stopped: this many rows arrived and there were
   * more. Alone among these forms it names no total — a reading cut at a
   * budget cannot know what it did not reach, and a second query to find out
   * would be the very cost the budget refused. Saying "more than this" is
   * the whole of what is known, and it is worth saying: a page cut in the
   * middle otherwise looks exactly like a conversation that ended. */
  | { kind: "rows"; returned: number };

/** The fields worth OPENING a session for — fetched only for new/changed
 * stubs. */
export interface AgentSessionFacts {
  cwd: string;
  title?: string;
  /** The session's transcript file, when the store has one — carried
   * explicitly so consumers never infer it from the ref's shape. */
  transcriptPath?: string;
  /** About the reading THIS describe made — never about the session as a
   * whole. A fast-path describe that never read the body has nothing to say
   * about it: absent means "this reading was complete OR stayed silent
   * about what it did not do". A consumer who needs to tell those apart
   * must know which reading it asked for. */
  shortfall?: Shortfall[];
}

export interface AgentTranscriptEntry {
  role: "user" | "assistant" | "other";
  text: string;
}

/** One live session held by a process OUTSIDE our panes — the CLI's own
 * interactive run or a background agent of its daemon. Identity is the
 * SESSION (the id a resume would refuse), and the rest is what a person
 * needs to recognize the conversation: its kind, its name, its state. */
export interface AgentLiveSession {
  /** The agent's own session id — the resume key this entry makes refuse. */
  sessionId: string;
  /** How the process holds it — the CLI's own vocabulary
   * (e.g. "interactive" | "background"). */
  kind: string;
  /** The conversation's name, when the CLI knows one. */
  name?: string;
  /** The CLI's own liveness state (e.g. "working" | "blocked" | "done"),
   * when it reports one. */
  state?: string;
}

/** A snapshot of the agent's live sessions — see
 * `AgentContribution.liveSessions`. */
export interface AgentLiveSessions {
  /** Every session currently held by an outside process. Refusing (a broken
   * CLI, a dead daemon, a timeout) is a legitimate answer the caller treats
   * as UNKNOWN — never as an empty list, which would read as "nothing is
   * live" and green-light exactly the action it must not take. */
  list(): Promise<AgentLiveSession[]>;
}

export interface TranscriptPage {
  entries: AgentTranscriptEntry[];
  /** Omissions from this read. Absent when the page is whole. */
  shortfall?: Shortfall[];
}

/** Read-only access to the agent's store. The host indexes and searches it. */
export interface AgentHistory {
  /** Enumerate sessions without reading their content. Only a complete
   * listing lets the host remove missing sessions from its index. */
  listing(): Promise<{ stubs: AgentSessionStub[]; complete: boolean }>;
  /** The facts worth indexing for one new or changed session. */
  describe(ref: string): Promise<AgentSessionFacts>;
  /** Searchable user and assistant turns. */
  content(ref: string): Promise<string>;
  /** Report omissions from this page independently of earlier index scans. */
  transcriptPage(
    ref: string,
    page: { offset: number; limit: number },
  ): Promise<TranscriptPage>;
}

/**
 * A reporter that runs INSIDE the agent (a mod, a plugin of the CLI's own)
 * and announces itself once, with a `companion.hello` envelope from the
 * agent's own process. Hooks stay the lane for everything they report; a
 * companion covers what they cannot.
 *
 * ONE source per process, by construction: what a companion covers is not
 * read twice and then reconciled — the host stops the other source for that
 * process when the hello lands. A process that never says hello keeps every
 * fallback it has today.
 */
export interface AgentCompanion {
  covers: readonly CompanionCover[];
}

/**
 * - `status-records`: the status lane of the agent's store tail. The
 *   companion states those facts itself, as they happen, so the host arms
 *   the tail with the usage watches alone.
 */
export type CompanionCover = "status-records";

/** Live only while the host owns an unbound local fork. A store operation
 * that has started must finish or reconcile its result before returning.
 * File scaffolding still belongs in ForkDiscard for restart recovery. */
export interface ForkPreparation {
  /** Use for every helper and the terminal so the service outlives the last helper. */
  readonly handoff: string;
  cancelled(): boolean;
  /** Register once, during fork.plan. The host awaits this on rollback of
   * this attempt only. Never remove an unverified or subsequently used copy. */
  onRollback(undo: (unbound: () => boolean) => Promise<void>): void;
}

export interface ForkPlanInput extends SpawnPlanInput {
  /** Available to built-in local service clients. Never sent over IPC. */
  preparation?: ForkPreparation;
  /** The source session being forked. */
  sessionId: string;
  /** API 105. The model and the effort the source last ran on, as its
   * `model.normalize` said. As for a resume, nobody asked for it now. */
  lastModel?: ModelChoice;
  /** The directory the session was recorded in. It may no longer exist —
   * recipes operate on the agent's store, never on the original dir. */
  sourceCwd: string;
  /** The session's transcript/rollout file — the exact source file for
   * copy-based recipes. The host answers it from the binding report, else
   * from the session index (walking the agent's store again on a miss);
   * absent only when neither knows it, which a recipe that copies refuses. */
  transcriptPath?: string;
}

/** A declarative service and the remaining client arguments. No pane
 * credentials belong here. The host owns one server per plugin. A
 * concurrent incompatible recipe is refused. Working directories belong to clients. */
export interface SharedClientPlan {
  /** Coverage of the final client, independent of the standalone plan. */
  roleCoverage?: SpawnPlanOutput["roleCoverage"];
  /** API 105. Set only if this client really carries `modelChoice`,
   * independent of the standalone plan. */
  modelDelivery?: ModelDelivery;
  service: {
    key: string;
    command: string;
    args: string[];
    env: [string, string][];
    /** Names of host environment variables that select the service profile.
     * The host supplies their values when starting the service. */
    inheritEnv?: string[];
    ready:
      | { kind: "jsonLine"; field: string; passwordEnv: string; probe?: "tcp" }
      | {
          kind: "unixSocket";
          prefix: string;
          /** Exchange one request and notification over the private socket. */
          probe?: {
            kind: "webSocket";
            method: string;
            /** JSON-encoded request parameters. */
            params: string;
            /** Required nonempty string in the matching response's result. */
            resultField: string;
            then: string;
          };
        };
    /** Prepended to the client's arguments, followed by the ready endpoint. */
    clientFlag: string;
    /** JSON for this built-in’s native client adapter. Excluded
     * from the service identity and environment. Never include secrets. */
    clientConfig?: string;
    /** Insert before this argument. Defaults to zero. */
    clientArgIndex?: number;
    /** Private directory shared by this generation and its clients only. */
    channelEnv?: string;
    /** Operation ID linking a preparatory service lease to this terminal.
     * Scoped to this plugin and launch, excluded from server identity. */
    handoff?: string;
  };
  /** Additional variable in the terminal for clients that filter the
   * environment of their plugin workers. Never forwarded to the service. */
  clientBridgeEnv?: string;
  /** Overrides for the PTY only. The host adds its bridge afterwards. */
  command?: string;
  env?: [string, string][];
  args?: string[];
  envDefaults?: [string, string][];
}

/** Mutate-in-place spawn plan: hooks adjust what the host will run. */
export interface SpawnPlanOutput {
  /** API 99. Set only if this plan installs the supplied role in system
   * or developer instructions for the process or its first conversation.
   * Leave absent when the host still needs to deliver the full role. */
  roleCoverage?: "process" | "conversation";
  /** API 105. Set only if this plan really carries `modelChoice`. Only a
   * shared client can leave it to a native adapter. */
  modelDelivery?: ModelDelivery & { via: "process" };
  /** Program to run; `null` = the user's shell. */
  command: string | null;
  args: string[];
  env: [string, string][];
  /** Environment DEFAULTS: applied only when the spawned process would not
   * already inherit the key — a value the user set themselves (shell
   * profile, launchctl) always wins over a default. Use for config-home
   * style variables a user may legitimately own; plain `env` always
   * overrides. The host initializes this list to `[]`. */
  envDefaults?: [string, string][];
  /** This plan starts its CLI in YOLO: set it when the plan carries
   * the CLI's own switch for it — the host takes the pane's mode from here
   * until the agent reports its own (`permission-mode`), so asking for YOLO
   * (`input.yolo`) and starting with it are told apart. A `bare.plan` sets it
   * too when its floor carries the switch. Absent = not in YOLO. */
  yolo?: boolean;
  /** What a `fork.plan`'s surgery made that only the start needs:
   * paths the HOST removes through this plugin's `fsWrite` capability —
   * `onceStarted` when the forked session reports its id, `ifNeverStarted`
   * when the pane goes away before it does (closed, its plan dropped, the
   * build discarded). A fork that leaves its scaffolding behind leaves the
   * store wrong, and only the host sees the moment it stops being needed.
   * Read only from a fork plan. */
  discard?: ForkDiscard;
}

export interface ForkDiscard {
  onceStarted?: string[];
  ifNeverStarted?: string[];
}
