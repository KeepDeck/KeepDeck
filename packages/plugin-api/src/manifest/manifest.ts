import { isJsonRecord, isJsonValue } from "../json.ts";
import {
  CAPABILITY_KINDS,
  type Capability,
  type CredentialDirectory,
  type CredentialSource,
  type EnvDefault,
  type NetDomain,
  type RpcServerDeclaration,
} from "./capabilities.ts";
import { isCommandPattern } from "./commandIds.ts";
import { hasUnsafeText } from "./text.ts";
import { isApiVersion, parseVersion, satisfiesApiFloor } from "./version.ts";

/**
 * The plugin manifest — the static half of a plugin, read BEFORE any of its
 * code runs. It carries identity, the API floor, the capability declaration,
 * and a summary of contributions so the host can show surfaces (and decide
 * activation) without loading the bundle. Unlike the deck's tolerant
 * persistence reads, manifest validation is STRICT and fails closed: a
 * plugin with a malformed manifest does not load, and the errors say why —
 * the manifest is a contract with a third party, not our own recoverable
 * data.
 */
export interface PluginManifest {
  /** Stable identity: lowercase segments separated by dots or hyphens
   * (e.g. `keepdeck.run`, `dev.example-preview`). Namespaces storage,
   * settings, and every contribution. */
  id: string;
  /** Human name shown in Experiments and consent UI. */
  name: string;
  /** The plugin's own semver — display and update bookkeeping only. */
  version: string;
  /** Minimum plugin-API REVISION this plugin needs — a plain integer floor
   * (see `API_VERSION`), not semver. */
  minApiVersion: number;
  /** What KIND of plugin this is (absent in the source manifest = `deck`).
   * The category scopes the contribution surface — validated here, enforced
   * again at registration — so a deck plugin can never sneak in an agent and
   * vice versa. */
  category: PluginCategory;
  description?: string;
  /** Marks the plugin as experimental — the host badges it in settings so a
   * user knows to expect rough edges. Absent = stable. */
  experimental?: boolean;
  /** Platform access the plugin may use; empty = pure UI. */
  capabilities: Capability[];
  /** Static contribution summary — what the plugin will register when
   * activated. Lets the host render tab strips and pick lazy-activation
   * moments without executing plugin code. Every list entry is the same
   * `{id, label}` shape: `label` is what a user sees in lists and consent —
   * runtime contributions carry their own richer fields. */
  contributes: {
    views?: ContributionSummary[];
    topBarActions?: ContributionSummary[];
    paneActions?: ContributionSummary[];
    /** File-open handlers: the plugin claims the host's "open this file"
     * gestures (terminal links), falling back to the system opener. */
    fileOpeners?: ContributionSummary[];
    /** Resident overlays: components the host keeps mounted while the
     * plugin is active, independent of dock/panel state. */
    overlays?: ContributionSummary[];
    agents?: AgentContributionSummary[];
    /** Commands the plugin registers in the command registry. Entry ids are
     * plain tokens; the registry id becomes `<pluginId>.<entryId>`. */
    commands?: ContributionSummary[];
    /** The plugin registers a host-rendered settings section. */
    settings?: boolean;
  };
}

/** One statically-declared contribution: identity plus a display name. */
export interface ContributionSummary {
  id: string;
  label: string;
}

/** An agent contribution additionally declares the program its agent needs
 * on PATH (`detect.bin` at registration — the host enforces the match). This
 * is what lets the host know a cli plugin's binary BEFORE any plugin code
 * runs, so availability (installed vs not) can gate activation centrally. */
export interface AgentContributionSummary extends ContributionSummary {
  bin?: string;
  /** Functional features this CLI integration provides. This is the ONE
   * support declaration: runtime contributions provide implementations, not
   * another capability list. */
  features: AgentFeatureDeclaration[];
}

/** One functional feature exposed by a CLI integration. Presence means
 * supported; absence means unsupported. The descriptor is self-presenting so
 * Settings can render future and third-party features without host changes. */
export interface AgentFeatureDeclaration {
  /** Stable semantic id, e.g. `session.resume` or `target.remote`. */
  id: string;
  label: string;
  /** Stable grouping token used for generic presentation and sorting. */
  group?: string;
  description?: string;
  /** Feature-specific static configuration. Shallow JSON by design: enough
   * for schemes/modes/limits without creating an unbounded schema language. */
  parameters?: Record<string, AgentFeatureParameter>;
}

export type AgentFeatureParameter =
  | string
  | number
  | boolean
  | null
  | readonly (string | number | boolean | null)[];

/**
 * Every binary a plugin's declared agents need — the host's availability
 * gate, which refuses to activate a plugin whose CLI is not installed.
 *
 * EVERY one, capability or not. Asking whether a name resolves on the PATH
 * is not running it, and a plugin that declares an agent without an `exec`
 * capability is still a plugin whose agent is missing: gating on the
 * filtered list quietly activated it and let it contribute an agent that
 * cannot start. What that capability governs is [`probeableAgentBins`].
 */
export function declaredAgentBins(manifest: PluginManifest): string[] {
  return (manifest.contributes.agents ?? [])
    .map((agent) => agent.bin)
    .filter((bin): bin is string => typeof bin === "string" && bin !== "");
}

/**
 * The subset of those binaries the host may RUN, to ask `--version`.
 *
 * A version probe is an execution — of a program named by a manifest field,
 * on behalf of a host that only wants to READ something. So it is gated by
 * the same `exec` capability that governs a session spawn, and by the same
 * rule: what is not covered is detected for presence and left alone. A
 * renderer for such an agent simply gets `null`, which every consumer
 * already reads as "assume the current schema".
 *
 * The host asks this of the manifest that OWNS the agent, never of the
 * installed set as a whole — see `probeableBinOfAgent`. A union would let a
 * plugin that declared nothing be probed on somebody else's consent.
 */
export function probeableAgentBins(manifest: PluginManifest): string[] {
  return declaredAgentBins(manifest).filter((bin) =>
    execCovers(manifest.capabilities, bin),
  );
}

/**
 * Whether a declared `exec` capability covers `subject` — the program a
 * session is about to spawn, a bin about to be probed, or the literal
 * `"$SHELL"` for the user's shell.
 *
 * An entry covers `subject` two ways: an exact string match, or a basename
 * match — declaring `"git"` covers a spawn of `/usr/bin/git`, because a
 * manifest author cannot be expected to guess the host's install path.
 *
 * There is no wildcard. `readManifest` rejects a bare `"*"` outright, so an
 * entry meaning "any program" cannot reach this function from a manifest —
 * and honouring one here anyway would only re-open the hole by a second
 * route.
 *
 * It lives beside the manifest reader because it is a rule ABOUT manifests,
 * and every asker needs the same answer: the spawn gate, the activation
 * gate, the consent UI previewing what a declaration will let through, and
 * `probeableAgentBins` above.
 */
/**
 * KNOWN GAP, recorded rather than fixed: the match below accepts a PATH as
 * well as a name, by comparing the path's last segment. So a manifest that
 * declares `node` also permits `/anywhere/node` — including a file the
 * plugin wrote itself. What consent shows ("node") and what is allowed
 * (any file so named, from anywhere) are therefore not the same statement.
 *
 * Left as it is deliberately: today the population that could exploit it is
 * empty (no third-party plugins exist), and the fix belongs with the wider
 * question of what an external plugin may run at all — see the `exec`
 * capability's own note. Tightening this to compare the RESOLVED path is
 * the shape of that fix when it comes.
 */
export function execCovers(
  capabilities: readonly Capability[],
  subject: string,
): boolean {
  const cut = Math.max(subject.lastIndexOf("/"), subject.lastIndexOf("\\"));
  const base = cut < 0 ? subject : subject.slice(cut + 1);
  return capabilities.some(
    (capability) =>
      capability.kind === "exec" &&
      capability.commands.some(
        (command) => command === subject || command === base,
      ),
  );
}

/** Plugin categories. `cli` teaches KeepDeck a coding agent — it may
 * contribute `agents` (plus a settings section) and nothing visual; `deck`
 * extends the deck's own chrome (views, actions, settings) and may not
 * contribute agents. Grouping in the Plugins UI follows this field. */
export type PluginCategory = "cli" | "deck";

/** Contribution kinds a `cli` plugin may NOT declare (they're deck chrome). */
const DECK_ONLY_KINDS = [
  "views",
  "topBarActions",
  "paneActions",
  "fileOpeners",
  "overlays",
] as const;

export type ManifestResult =
  | { ok: true; manifest: PluginManifest }
  | { ok: false; errors: string[] };

const ID_PATTERN = /^[a-z][a-z0-9]*(?:[.-][a-z0-9]+)*$/;

/** Name length cap — the name rides in front of notification titles, so it
 * shares their "a glance, not a document" budget. */
const NAME_MAX = 40;

/** A bare hostname (dotted labels, `localhost`, IPv4) with an optional port —
 * the only shape a `net` domain may take, since each is spliced into a CSP
 * header. Deliberately excludes schemes, paths, and any separator/whitespace. */
const HOSTNAME = /^[a-z0-9]([a-z0-9-]*[a-z0-9])?(\.[a-z0-9]([a-z0-9-]*[a-z0-9])?)*(:\d{1,5})?$/i;

function safeRelativePath(value: string): boolean {
  const segments = value.split("/");
  return (
    value.length > 0 &&
    !value.startsWith("/") &&
    segments.every((segment) => segment !== "" && segment !== "." && segment !== "..")
  );
}

/** A contribution id — a plain token safe as both a URL path component and a
 * registry key. No dots/slashes/whitespace. */
const CONTRIB_ID = /^[a-zA-Z0-9_-]+$/;

/** A declared path that is nothing but the filesystem root or the whole
 * home: "/", "~", "~/" — and their trivial spellings ("//", "~//"), which
 * canonicalize to the same roots and would slip a literal comparison. Such
 * a root bounds nothing: the containment proof passes for every target
 * under it. Deeper prefixes ("/Users", "/private") are a policy question
 * (which stores are legitimate?), deliberately not decided here. */
const UNBOUNDED_PATH = /^~?\/*$/;

/**
 * Validate an untrusted manifest value. Collects EVERY problem instead of
 * stopping at the first — a plugin author fixes the whole list in one round.
 */
export function readManifest(value: unknown): ManifestResult {
  const errors: string[] = [];
  if (!isJsonRecord(value)) {
    return { ok: false, errors: ["manifest must be a JSON object"] };
  }

  const id = typeof value.id === "string" ? value.id : null;
  if (!id) errors.push("id: required string");
  else if (!ID_PATTERN.test(id))
    errors.push(
      `id: "${id}" must be lowercase segments separated by "." or "-"`,
    );

  // The name is a TRUST SIGNAL: the host prefixes it onto every notification
  // the plugin sends, and the plugin list shows it as the plugin's face. So
  // it must stay one short visible line (no control/bidi restructuring), stay
  // bounded (it is prepended AFTER other length caps), and must not claim to
  // be the app itself.
  const name = typeof value.name === "string" ? value.name.trim() : "";
  if (!name) errors.push("name: required non-empty string");
  else if (name.length > NAME_MAX)
    errors.push(`name: longer than ${NAME_MAX} characters`);
  else if (hasUnsafeText(name))
    errors.push("name: control or bidi characters are not allowed");
  else if (name.toLowerCase() === "keepdeck")
    errors.push(`name: "${name}" impersonates the app`);

  const version = typeof value.version === "string" ? value.version : "";
  if (!parseVersion(version))
    errors.push(`version: "${version}" is not major.minor.patch`);

  const minApiVersion = isApiVersion(value.minApiVersion)
    ? value.minApiVersion
    : null;
  if (minApiVersion === null)
    errors.push(
      `minApiVersion: ${JSON.stringify(value.minApiVersion)} must be a non-negative integer`,
    );

  const capabilities = readCapabilities(value.capabilities, errors);
  const contributes = readContributes(value.contributes, errors);
  // Older manifests remain readable for installation diagnostics.
  if (satisfiesApiFloor(minApiVersion)) {
    if (isJsonRecord(value.contributes) && "dockTabs" in value.contributes) {
      errors.push("contributes.dockTabs: use contributes.views");
    }
    if (contributes.views?.some((view) => view.id === "__main__")) {
      errors.push('contributes.views: "__main__" is reserved for the plugin logic document');
    }
  }
  const category = readCategory(value.category, errors);

  // The category bounds the contribution surface — a manifest crossing the
  // line is invalid, not silently trimmed.
  if (category === "cli") {
    for (const kind of DECK_ONLY_KINDS) {
      if (contributes[kind])
        errors.push(`contributes.${kind}: a "cli" plugin contributes agents, not deck chrome`);
    }
  } else if (contributes.agents) {
    errors.push(`contributes.agents: requires category "cli"`);
  }

  // A missing id or floor has its error above; the checks name them again
  // only so the manifest below is built from the values themselves.
  if (errors.length > 0 || id === null || minApiVersion === null) return { ok: false, errors };
  return {
    ok: true,
    manifest: {
      id,
      name,
      version,
      minApiVersion,
      category,
      ...(typeof value.description === "string" && value.description.trim()
        ? { description: value.description.trim() }
        : {}),
      ...(value.experimental === true ? { experimental: true } : {}),
      capabilities,
      contributes,
    },
  };
}

/** Strict, fail-closed: an unknown capability kind is an error (see
 * `capabilities.ts`), and each kind's payload must be exactly right. */
function readCapabilities(value: unknown, errors: string[]): Capability[] {
  if (value === undefined) return [];
  if (!Array.isArray(value)) {
    errors.push("capabilities: must be an array");
    return [];
  }
  const out: Capability[] = [];
  value.forEach((cap, i) => {
    const at = `capabilities[${i}]`;
    if (!isJsonRecord(cap) || typeof cap.kind !== "string") {
      errors.push(`${at}: must be an object with a "kind"`);
      return;
    }
    switch (cap.kind) {
      case "exec":
        if (!isStringArray(cap.commands) || cap.commands.length === 0)
          errors.push(`${at}: exec needs a non-empty "commands" string array`);
        // The same rule `commands` already applies, for the same reason: a
        // wildcard makes consent meaningless — the user is asked to approve
        // "run programs" with nothing named. `exec` is the more dangerous of
        // the two and had no guard at all.
        else if (cap.commands.some((command) => command === "*"))
          errors.push(
            `${at}: exec "commands" must name programs — the "*" wildcard is not allowed`,
          );
        else {
          const servers = readRpcServers(cap.servers, `${at}.servers`, cap.commands, errors);
          if (servers !== null) {
            out.push({
              kind: "exec",
              commands: cap.commands,
              ...(servers.length > 0 ? { servers } : {}),
            });
          }
        }
        return;
      case "fs":
        if (cap.scope !== "workspace" && cap.scope !== "everywhere")
          errors.push(`${at}: fs "scope" must be "workspace" or "everywhere"`);
        else out.push({ kind: "fs", scope: cap.scope });
        return;
      case "fsWrite":
        if (!isStringArray(cap.paths) || cap.paths.length === 0)
          errors.push(`${at}: fsWrite needs a non-empty "paths" string array`);
        // A path that is only whitespace deserves its own message — the
        // root guard's regex happens to catch "", but "a root is not
        // allowed" about an empty string sends the author hunting for a
        // slash that isn't there.
        else if (cap.paths.some((path) => path.trim() === ""))
          errors.push(`${at}: fsWrite "paths" must not contain an empty entry`);
        // The same rule `exec` and `commands` already enforce, for the most
        // dangerous capability of the three: a root of "/" (or the whole
        // home) clears the containment proof for EVERY absolute target, and
        // consent renders it as "write inside /" — honest and useless,
        // nothing named for the user to weigh. Every supported agent reads
        // an on-disk config that can define hook commands, so unbounded
        // write is arbitrary execution without declaring `exec`.
        else if (cap.paths.some((path) => UNBOUNDED_PATH.test(path)))
          errors.push(
            `${at}: fsWrite "paths" must name directory prefixes — a root "/" or "~/" is not allowed`,
          );
        else out.push({ kind: "fsWrite", paths: cap.paths });
        break;
      case "sqliteReadonly":
        if (!isStringArray(cap.paths) || cap.paths.length === 0)
          errors.push(`${at}: sqliteReadonly needs a non-empty "paths" string array`);
        else if (cap.paths.some((path) => path.trim() === ""))
          errors.push(
            `${at}: sqliteReadonly "paths" must not contain an empty entry`,
          );
        else if (cap.paths.some((path) => UNBOUNDED_PATH.test(path)))
          errors.push(
            `${at}: sqliteReadonly "paths" must name directory prefixes — a root "/" or "~/" is not allowed`,
          );
        else out.push({ kind: "sqliteReadonly", paths: cap.paths });
        break;
      case "git":
        if (cap.scope !== "workspace" && cap.scope !== "everywhere")
          errors.push(`${at}: git "scope" must be "workspace" or "everywhere"`);
        else out.push({ kind: "git", scope: cap.scope });
        return;
      case "net": {
        const net = readNet(cap, at, errors);
        if (net) out.push(net);
        return;
      }
      case "env":
        if (!isStringArray(cap.names) || cap.names.length === 0)
          errors.push(`${at}: env needs a non-empty "names" string array`);
        else if (cap.names.some((name) => !ENV_NAME.test(name)))
          errors.push(`${at}: env names must be identifiers like HOME_DIR — no "*", "=" or spaces`);
        else if (new Set(cap.names).size !== cap.names.length)
          errors.push(`${at}: env names must not repeat`);
        else out.push({ kind: "env", names: cap.names });
        return;
      case "legacyDownloads":
        if (!Array.isArray(cap.migrations) || cap.migrations.length === 0) {
          errors.push(`${at}: legacyDownloads needs non-empty "migrations"`);
        } else {
          const migrations = cap.migrations.flatMap((raw, index) => {
            const field = `${at}.migrations[${index}]`;
            if (!isJsonRecord(raw)) {
              errors.push(`${field}: must be an object`);
              return [];
            }
            if (
              typeof raw.source !== "string" ||
              typeof raw.target !== "string" ||
              !safeRelativePath(raw.source) ||
              !safeRelativePath(raw.target)
            ) {
              errors.push(`${field}: source and target must be safe relative paths`);
              return [];
            }
            if (
              raw.stripSingleRoots !== undefined &&
              typeof raw.stripSingleRoots !== "boolean"
            ) {
              errors.push(`${field}: stripSingleRoots must be boolean`);
              return [];
            }
            return [{
              source: raw.source,
              target: raw.target,
              ...(raw.stripSingleRoots === true ? { stripSingleRoots: true } : {}),
            }];
          });
          if (migrations.length === cap.migrations.length) {
            out.push({ kind: "legacyDownloads", migrations });
          }
        }
        return;
      case "ports":
        out.push({ kind: "ports" });
        return;
      case "open":
        out.push({ kind: "open" });
        return;
      case "mic":
        out.push({ kind: "mic" });
        return;
      case "notifications":
        out.push({ kind: "notifications" });
        return;
      case "clipboardWrite":
        out.push({ kind: "clipboardWrite" });
        return;
      case "clipboardRead":
        out.push({ kind: "clipboardRead" });
        return;
      case "commands":
        if (!isStringArray(cap.execute) || cap.execute.length === 0)
          errors.push(`${at}: commands needs a non-empty "execute" string array`);
        else if (cap.execute.some((p) => !isCommandPattern(p)))
          errors.push(
            `${at}: commands execute patterns must be dotted ids like "team.create" or namespace wildcards like "agent.*" (a bare "*" is not allowed)`,
          );
        else out.push({ kind: "commands", execute: cap.execute });
        return;
      default:
        errors.push(
          `${at}: unknown kind "${cap.kind}" (known: ${CAPABILITY_KINDS.join(", ")})`,
        );
    }
  });
  checkEnvReferences(out, errors);
  return out;
}

/** An environment variable name: what a shell would accept, nothing that
 * could enumerate or assign. */
const ENV_NAME = /^[A-Za-z_][A-Za-z0-9_]{0,127}$/;

/** A `net` capability: literal hosts or variable-chosen origins, and the
 * credential sources whose tokens only its own domains may receive. */
function readNet(cap: Record<string, unknown>, at: string, errors: string[]): Capability | null {
  const before = errors.length;
  const domains = Array.isArray(cap.domains) && cap.domains.length > 0 ? cap.domains : null;
  if (!domains) {
    errors.push(`${at}: net needs a non-empty "domains" array`);
    return null;
  }
  const read = domains.flatMap((domain): NetDomain[] => {
    if (typeof domain === "string") {
      // Strict hostname grammar: a literal is interpolated into the realm's
      // CSP `connect-src` — a value carrying a space, `;`, or a CR/LF would
      // inject a directive or break the header outright, so a non-hostname
      // is a manifest ERROR, not a silently-passed string.
      if (HOSTNAME.test(domain)) return [domain];
      errors.push(
        `${at}: net domains must be bare hostnames (optionally :port), no wildcards or separators`,
      );
      return [];
    }
    const reference = readEnvDefault(domain, `${at}.domains`, errors, ["env", "default"]);
    if (reference && !HTTP_URL.test(reference.default)) {
      errors.push(`${at}.domains: a variable's default must be an http(s) URL`);
      return [];
    }
    return reference ? [reference] : [];
  });
  const credentials = readCredentials(cap.credentials, `${at}.credentials`, errors);
  if (errors.length > before || credentials === null) return null;
  return {
    kind: "net",
    domains: read,
    ...(credentials.length > 0 ? { credentials } : {}),
  };
}

/** An absolute http(s) URL with a host and nothing a header could split on. */
const HTTP_URL = /^https?:\/\/[^\s/?#@]+(?:[/?#][^\s]*)?$/;

function readEnvDefault(
  value: unknown,
  at: string,
  errors: string[],
  keys: readonly string[],
): EnvDefault | null {
  if (
    !isJsonRecord(value) ||
    typeof value.env !== "string" ||
    !ENV_NAME.test(value.env) ||
    typeof value.default !== "string" ||
    value.default === "" ||
    Object.keys(value).some((key) => !keys.includes(key))
  ) {
    errors.push(`${at}: a variable reference is exactly { env, default${keys.includes("append") ? ", append?" : ""} }`);
    return null;
  }
  return { env: value.env, default: value.default };
}

/** A path a literal or a default may name: absolute or `~/`, never a root
 * that bounds nothing. */
function boundedAbsolute(path: string): boolean {
  return (path.startsWith("/") || path.startsWith("~/")) && !UNBOUNDED_PATH.test(path);
}

function readCredentials(value: unknown, at: string, errors: string[]): CredentialSource[] | null {
  if (value === undefined) return [];
  if (!Array.isArray(value)) {
    errors.push(`${at}: must be an array`);
    return null;
  }
  const before = errors.length;
  const sources = value.flatMap((raw, index): CredentialSource[] => {
    const field = `${at}[${index}]`;
    if (!isJsonRecord(raw) || typeof raw.id !== "string" || !CONTRIB_ID.test(raw.id)) {
      errors.push(`${field}: needs an "id" that is a plain token`);
      return [];
    }
    if (!isStringArray(raw.tokenFields) || raw.tokenFields.length === 0 || raw.tokenFields.includes("")) {
      errors.push(`${field}: "tokenFields" must be a non-empty array of field names`);
      return [];
    }
    const dir = readCredentialDirectory(raw.dir, `${field}.dir`, errors);
    return dir === null ? [] : [{ id: raw.id, dir, tokenFields: raw.tokenFields }];
  });
  return errors.length > before ? null : sources;
}

function readCredentialDirectory(value: unknown, at: string, errors: string[]): CredentialDirectory | null {
  if (typeof value === "string") {
    if (boundedAbsolute(value)) return value;
    errors.push(`${at}: must be an absolute or ~/ directory, not a root`);
    return null;
  }
  const reference = readEnvDefault(value, at, errors, ["env", "default", "append"]);
  if (!reference) return null;
  if (!boundedAbsolute(reference.default)) {
    errors.push(`${at}: the default must be an absolute or ~/ directory, not a root`);
    return null;
  }
  const append = isJsonRecord(value) ? value.append : undefined;
  if (append === undefined) return reference;
  if (typeof append !== "string" || !safeRelativePath(append) || append.includes("\\")) {
    errors.push(`${at}: "append" must be a plain relative path`);
    return null;
  }
  return { ...reference, append };
}

/** Every variable a `net` entry refers to is one an `env` capability
 * declares — wherever in the list either stands — and every credential
 * source id is unique across the plugin. */
function checkEnvReferences(capabilities: readonly Capability[], errors: string[]): void {
  const declared = new Set(capabilities.flatMap((cap) => (cap.kind === "env" ? cap.names : [])));
  const ids = new Set<string>();
  for (const cap of capabilities) {
    if (cap.kind !== "net") continue;
    const references = [
      ...cap.domains.flatMap((domain) => (typeof domain === "string" ? [] : [domain.env])),
      ...(cap.credentials ?? []).flatMap((source) => (typeof source.dir === "string" ? [] : [source.dir.env])),
    ];
    for (const name of references.filter((name) => !declared.has(name)))
      errors.push(`capabilities: ${name} is referred to but no "env" capability declares it`);
    for (const source of cap.credentials ?? []) {
      if (ids.has(source.id)) errors.push(`capabilities: credential source "${source.id}" is declared twice`);
      ids.add(source.id);
    }
  }
}

/** An `exec` capability's `servers`: each runs one of the capability's own
 * commands, by name, and names at least one callable method. The handshake
 * is the host's, so it is never among the methods. `null` when any entry
 * is wrong, so the capability is refused whole. */
function readRpcServers(
  value: unknown,
  at: string,
  commands: readonly string[],
  errors: string[],
): RpcServerDeclaration[] | null {
  if (value === undefined) return [];
  if (!Array.isArray(value)) {
    errors.push(`${at}: must be an array`);
    return null;
  }
  const before = errors.length;
  const ids = new Set<string>();
  const servers = value.flatMap((raw, index): RpcServerDeclaration[] => {
    const field = `${at}[${index}]`;
    if (!isJsonRecord(raw)) {
      errors.push(`${field}: must be an object`);
      return [];
    }
    const { id, command, args, methods, handshake } = raw;
    if (typeof id !== "string" || !CONTRIB_ID.test(id)) {
      errors.push(`${field}: "id" must be a plain token`);
      return [];
    }
    if (ids.has(id)) errors.push(`${field}: "id" ${id} is declared twice`);
    ids.add(id);
    if (typeof command !== "string" || !commands.includes(command) || /[/\\]/.test(command))
      errors.push(`${field}: "command" must be one of this capability's commands, by name`);
    if (!isStringArray(args)) errors.push(`${field}: "args" must be a string array`);
    if (!isStringArray(methods) || methods.length === 0 || methods.some((method) => method === ""))
      errors.push(`${field}: "methods" must be a non-empty array of method names`);
    const shake = readHandshake(handshake, `${field}.handshake`, errors);
    if (shake && isStringArray(methods) && methods.some((m) => m === shake.method || m === shake.then))
      errors.push(`${field}: the handshake is the host's — its methods cannot be callable`);
    if (errors.length > before || typeof command !== "string" || !isStringArray(args) || !isStringArray(methods))
      return [];
    return [{ id, command, args, methods, ...(shake ? { handshake: shake } : {}) }];
  });
  return errors.length > before ? null : servers;
}

function readHandshake(
  value: unknown,
  at: string,
  errors: string[],
): RpcServerDeclaration["handshake"] | undefined {
  if (value === undefined) return undefined;
  if (!isJsonRecord(value) || typeof value.method !== "string" || value.method === "") {
    errors.push(`${at}: must be an object with a "method"`);
    return undefined;
  }
  if (value.then !== undefined && (typeof value.then !== "string" || value.then === "")) {
    errors.push(`${at}: "then" must be a method name`);
    return undefined;
  }
  const { params } = value;
  if (params !== undefined && !isJsonValue(params)) {
    errors.push(`${at}: "params" must be JSON`);
    return undefined;
  }
  return {
    method: value.method,
    ...(params !== undefined ? { params } : {}),
    ...(typeof value.then === "string" ? { then: value.then } : {}),
  };
}

/** `category` is optional in the source manifest — absent means `deck`, the
 * common case — but always resolved in the parsed result. */
function readCategory(value: unknown, errors: string[]): PluginCategory {
  if (value === undefined) return "deck";
  if (value === "cli" || value === "deck") return value;
  errors.push(`category: ${JSON.stringify(value)} must be "cli" or "deck"`);
  return "deck";
}

function readContributes(
  value: unknown,
  errors: string[],
): PluginManifest["contributes"] {
  if (value === undefined) return {};
  if (!isJsonRecord(value)) {
    errors.push("contributes: must be an object");
    return {};
  }
  const out: PluginManifest["contributes"] = {};
  const views = readSummaries(value.views, "views", errors);
  if (views) {
    if (new Set(views.map((view) => view.id)).size !== views.length) {
      errors.push("contributes.views: duplicate view id");
    }
    out.views = views;
  }
  const topBarActions = readSummaries(
    value.topBarActions,
    "topBarActions",
    errors,
  );
  if (topBarActions) out.topBarActions = topBarActions;
  const paneActions = readSummaries(value.paneActions, "paneActions", errors);
  if (paneActions) out.paneActions = paneActions;
  const fileOpeners = readSummaries(value.fileOpeners, "fileOpeners", errors);
  if (fileOpeners) out.fileOpeners = fileOpeners;
  const overlays = readSummaries(value.overlays, "overlays", errors);
  if (overlays) out.overlays = overlays;
  const agents = readAgentSummaries(value.agents, errors);
  if (agents) out.agents = agents;
  const commands = readSummaries(value.commands, "commands", errors);
  if (commands) out.commands = commands;
  if (value.settings !== undefined) {
    if (typeof value.settings !== "boolean")
      errors.push("contributes.settings: must be a boolean");
    else out.settings = value.settings;
  }
  return out;
}

/** One summary list; `undefined` when absent, invalid, or empty (an entry
 * error is reported but never drops the whole list's valid siblings). */
function readSummaries(
  value: unknown,
  key: string,
  errors: string[],
): ContributionSummary[] | undefined {
  if (value === undefined) return undefined;
  if (!Array.isArray(value)) {
    errors.push(`contributes.${key}: must be an array`);
    return undefined;
  }
  const read: ContributionSummary[] = [];
  value.forEach((entry, i) => {
    const summary = readSummaryEntry(entry, key, i, errors);
    if (summary) read.push(summary);
  });
  return read.length > 0 ? read : undefined;
}

/** Validate one summary entry's base `{id, label}`; null (with the error
 * recorded) when invalid. The SINGLE source of the id rule — a contribution
 * id is used as a URL path component (an external view's `<id>.html`
 * document) and as a registry key, so it must be a plain token; kind-specific
 * readers (agents add `bin`) build on this so the rule can never drift
 * between contribution kinds. */
function readSummaryEntry(
  entry: unknown,
  key: string,
  i: number,
  errors: string[],
): ContributionSummary | null {
  if (
    !isJsonRecord(entry) ||
    typeof entry.id !== "string" ||
    !entry.id.trim() ||
    typeof entry.label !== "string" ||
    !entry.label.trim()
  ) {
    errors.push(`contributes.${key}[${i}]: needs string "id" and "label"`);
    return null;
  }
  if (!CONTRIB_ID.test(entry.id)) {
    errors.push(
      `contributes.${key}[${i}]: id "${entry.id}" must be alphanumerics, "-" or "_" only`,
    );
    return null;
  }
  return { id: entry.id, label: entry.label };
}

/** Agent summaries share the base {id, label} rules (readSummaryEntry) and
 * add the optional `bin` — when present it must be a non-empty plain program
 * name (it is resolved against PATH at detection time, so no paths or
 * whitespace). One pass over the raw entries: joining `bin` back by index
 * across a filtered intermediate would misalign fields the moment an invalid
 * sibling drops. */
function readAgentSummaries(
  value: unknown,
  errors: string[],
): AgentContributionSummary[] | undefined {
  if (value === undefined) return undefined;
  if (!Array.isArray(value)) {
    errors.push(`contributes.agents: must be an array`);
    return undefined;
  }
  const read: AgentContributionSummary[] = [];
  const ids = new Set<string>();
  value.forEach((entry, i) => {
    const summary = readSummaryEntry(entry, "agents", i, errors);
    if (!summary) return;
    if (ids.has(summary.id)) {
      errors.push(
        `contributes.agents[${i}].id: duplicate agent "${summary.id}"`,
      );
      return;
    }
    ids.add(summary.id);
    if (!isJsonRecord(entry)) return;
    const record = entry;
    const bin = record.bin;
    if (
      bin !== undefined &&
      (typeof bin !== "string" || !CONTRIB_ID.test(bin))
    ) {
      errors.push(
        `contributes.agents[${i}]: bin must be a plain program name (alphanumerics, "-" or "_")`,
      );
      return;
    }
    const features = readAgentFeatures(record.features, i, errors);
    read.push({
      ...summary,
      ...(typeof bin === "string" ? { bin } : {}),
      features: features ?? [],
    });
  });
  return read.length > 0 ? read : undefined;
}

const FEATURE_ID = /^[a-z][a-z0-9]*(?:[.-][a-z0-9]+)*$/;
const FEATURE_GROUP = /^[a-z][a-z0-9-]*$/;
const FEATURE_PARAMETER = /^[a-z][a-zA-Z0-9]*$/;
const FEATURE_LABEL_MAX = 80;
const FEATURE_DESCRIPTION_MAX = 240;

function readAgentFeatures(
  value: unknown,
  agentIndex: number,
  errors: string[],
): AgentFeatureDeclaration[] | undefined {
  const at = `contributes.agents[${agentIndex}].features`;
  if (value === undefined) {
    errors.push(`${at}: required`);
    return undefined;
  }
  if (!Array.isArray(value)) {
    errors.push(`${at}: must be an array`);
    return undefined;
  }

  const features: AgentFeatureDeclaration[] = [];
  const ids = new Set<string>();
  value.forEach((raw, featureIndex) => {
    const field = `${at}[${featureIndex}]`;
    if (!isJsonRecord(raw)) {
      errors.push(`${field}: must be an object`);
      return;
    }
    const id = typeof raw.id === "string" ? raw.id : "";
    const label = typeof raw.label === "string" ? raw.label.trim() : "";
    if (!FEATURE_ID.test(id)) {
      errors.push(
        `${field}.id: must be lowercase segments separated by "." or "-"`,
      );
      return;
    }
    if (ids.has(id)) {
      errors.push(`${field}.id: duplicate feature "${id}"`);
      return;
    }
    if (
      label === "" ||
      label.length > FEATURE_LABEL_MAX ||
      hasUnsafeText(label)
    ) {
      errors.push(
        `${field}.label: must be a safe non-empty string of at most ${FEATURE_LABEL_MAX} characters`,
      );
      return;
    }

    const group = raw.group;
    if (
      group !== undefined &&
      (typeof group !== "string" || !FEATURE_GROUP.test(group))
    ) {
      errors.push(`${field}.group: must be a lowercase token`);
      return;
    }
    const description =
      typeof raw.description === "string" ? raw.description.trim() : undefined;
    if (
      raw.description !== undefined &&
      (description === "" ||
        description === undefined ||
        description.length > FEATURE_DESCRIPTION_MAX ||
        hasUnsafeText(description))
    ) {
      errors.push(
        `${field}.description: must be a safe non-empty string of at most ${FEATURE_DESCRIPTION_MAX} characters`,
      );
      return;
    }
    const parameters = readFeatureParameters(raw.parameters, field, errors);
    if (parameters === null) return;

    ids.add(id);
    features.push({
      id,
      label,
      ...(typeof group === "string" ? { group } : {}),
      ...(description !== undefined ? { description } : {}),
      ...(parameters !== undefined ? { parameters } : {}),
    });
  });
  return features;
}

function readFeatureParameters(
  value: unknown,
  featureField: string,
  errors: string[],
): Record<string, AgentFeatureParameter> | undefined | null {
  if (value === undefined) return undefined;
  if (!isJsonRecord(value)) {
    errors.push(`${featureField}.parameters: must be an object`);
    return null;
  }
  const parameters: Record<string, AgentFeatureParameter> = {};
  for (const [key, raw] of Object.entries(value)) {
    if (!FEATURE_PARAMETER.test(key)) {
      errors.push(
        `${featureField}.parameters: key "${key}" must be a lowercase or camelCase token`,
      );
      return null;
    }
    if (!isFeatureParameter(raw)) {
      errors.push(
        `${featureField}.parameters.${key}: must be a JSON scalar or an array of JSON scalars`,
      );
      return null;
    }
    parameters[key] = raw;
  }
  return parameters;
}

function isFeatureParameter(value: unknown): value is AgentFeatureParameter {
  if (value === null || typeof value === "string" || typeof value === "boolean")
    return true;
  if (typeof value === "number") return Number.isFinite(value);
  return (
    Array.isArray(value) &&
    value.every(
      (entry) =>
        entry === null ||
        typeof entry === "string" ||
        typeof entry === "boolean" ||
        (typeof entry === "number" && Number.isFinite(entry)),
    )
  );
}


function isStringArray(value: unknown): value is string[] {
  return Array.isArray(value) && value.every((v) => typeof v === "string");
}
