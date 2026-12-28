import { isJsonRecord } from "@keepdeck/plugin-api";
import { isStringRecord, keyList } from "../json";
/**
 * The user's library of MCP servers ([mcp] — one definition, every CLI).
 *
 * A server is one small JSON document under KeepDeck's home; its NAME is the
 * file's name, so the two cannot drift. The Rust `mcp/library` adapter moves
 * the bytes; this module owns the RULES — where a server lives, what a stored
 * body is, what makes a name acceptable to every client — and the codec that
 * reads and writes the file.
 *
 * The shape is CLOSED and read strictly. Each CLI's config schema is strict
 * too, and the implementation this replaces let a free-form "extras" bag
 * through: one wrong-typed key took every codex or opencode pane down with
 * it. A key this app cannot render is a key no agent would get, so a file
 * carrying one is reported as malformed rather than half-served.
 */

/** Where a server lives — its distribution boundary. */
export type McpScope = { kind: "global" } | { kind: "workspace"; wsId: string };

/** Whether two scopes name the SAME library. Here rather than at a call site
 * because every surface that groups, filters or looks a server up asks it. */
export function sameMcpScope(a: McpScope, b: McpScope): boolean {
  if (a.kind === "global") return b.kind === "global";
  return b.kind === "workspace" && a.wsId === b.wsId;
}

/** The scope a stored server lives in. Takes the stored row's shape
 * structurally — the domain must not reach for the IPC type that mirrors it. A
 * workspace row with no id keeps an empty id, which matches no real workspace
 * and so stays out of every live library. */
export function mcpScopeOf(stored: {
  scope: "global" | "workspace";
  wsId: string | null;
}): McpScope {
  return stored.scope === "global"
    ? { kind: "global" }
    : { kind: "workspace", wsId: stored.wsId ?? "" };
}

/** A scope as a stable string — for a React key, a map key, a log line. */
export const mcpScopeKey = (scope: McpScope): string =>
  scope.kind === "global" ? "global" : `ws:${scope.wsId}`;

/** Which server a caller means: a library, and a name within it. */
export interface McpServerRef {
  scope: McpScope;
  name: string;
}

/** Whether two references name the SAME server — identity, stated once, for
 * every surface that looks a row up. */
export const sameMcpRef = (a: McpServerRef, b: McpServerRef): boolean =>
  a.name === b.name && sameMcpScope(a.scope, b.scope);

interface McpConnectionOptions {
  shareConnection?: boolean;
}

/** Whether a NEW server shares its connection when its author does not say.
 * A stored file without the key stays private: 0.38.0 wrote "off" that way. */
export const NEW_MCP_SERVER_SHARES_CONNECTION = true;

/** Keep the original file and spec shape unless sharing is enabled. */
export function mcpConnectionOptions(shareConnection?: boolean): McpConnectionOptions {
  return shareConnection === true ? { shareConnection } : {};
}

/** A server the CLI spawns. `env` holds the literal values the process needs
 * — the library is the one place they are stored; how they reach the process
 * (never on argv) is the injection's business. */
export interface McpStdioBody extends McpConnectionOptions {
  transport: "stdio";
  command: string;
  args: string[];
  env: Record<string, string>;
}

/** A server the CLI reaches. `headers` are literal; the bearer token, when
 * there is one, is stored here and referenced from the config by name. */
export interface McpHttpBody extends McpConnectionOptions {
  transport: "http";
  url: string;
  headers: Record<string, string>;
  bearerToken?: string;
  /** A host-only login reference. Never a token or a plugin option. */
  oauth?: string;
}

/** Keep an explicitly signed-out entry in its scope without making it anonymous. */
export const MCP_SIGNED_OUT = "signed-out";

export type McpServerBody = McpStdioBody | McpHttpBody;

/** A server as the editor and the commands work with it. */
export interface McpServerDraft {
  name: string;
  body: McpServerBody;
}

/** The naming rule in words, for whoever has to explain a refusal. */
export const MCP_SERVER_NAME_RULE =
  "letters, digits, hyphens and underscores, starting with a letter or digit, 64 characters at most";

/** A server name must survive every client's tool-name grammar (`[A-Za-z0-9_-]`,
 * no dots — tool names flatten namespaces with underscores precisely because
 * external grammars refuse dots) AND the path wall the file is stored behind
 * (a plain segment, starting alphanumeric). The intersection, stated once. */
const SERVER_NAME = /^[A-Za-z0-9][A-Za-z0-9_-]{0,63}$/;

export function isValidMcpServerName(name: string): boolean {
  return SERVER_NAME.test(name);
}

/** What is wrong with a server name, or `null` when nothing is. A VERDICT
 * rather than a predicate: a caller needs the same answer for its gate and
 * for what it puts on screen. */
export function mcpServerNameProblem(name: string): "empty" | "invalid" | null {
  if (name.trim() === "") return "empty";
  return isValidMcpServerName(name) ? null : "invalid";
}

/** Whether a remote server carries two credentials — a literal
 * `Authorization` header AND a bearer token. Refused, in one place, because
 * the dialects would otherwise disagree on which wins: two of them fold the
 * token into the header, two hand the CLI both. */
const carriesTwoCredentials = (body: McpHttpBody): boolean =>
  (body.oauth !== undefined && body.bearerToken !== undefined) ||
  ((body.oauth !== undefined || body.bearerToken !== undefined) &&
    Object.keys(body.headers).some((key) => key.toLowerCase() === "authorization"));

/** What is wrong with a body a caller authored, or `null` when nothing is.
 * The stored-file reader refuses the same things; this is the authoring-time
 * verdict so a form can say which field. */
export type McpServerBodyProblem =
  | "empty-command"
  | "empty-url"
  /** A literal `Authorization` header beside a bearer token. */
  | "two-credentials"
  | null;

export function mcpServerBodyProblem(body: McpServerBody): McpServerBodyProblem {
  if (body.transport === "stdio") {
    return body.command.trim() === "" ? "empty-command" : null;
  }
  if (body.url.trim() === "") return "empty-url";
  return carriesTwoCredentials(body) ? "two-credentials" : null;
}

/** A body as it may leave the app through a door that must not carry a
 * credential: a spawned server's environment by NAME only, an endpoint's
 * token as a yes or no. The one statement of which fields are secrets. */
export type McpServerSummary = { shareConnection: boolean } & (
  | { transport: "stdio"; command: string; args: string[]; env: string[] }
  | { transport: "http"; url: string; headers: Record<string, string>; bearerToken: boolean; browserSignIn?: true }
);

export function mcpServerSummary(body: McpServerBody): McpServerSummary {
  // Stated either way: a reader must tell a private server from one whose
  // author never decided, which an absent key could not.
  const connection = { shareConnection: body.shareConnection === true };
  return body.transport === "stdio"
    ? {
        transport: "stdio",
        command: body.command,
        args: body.args,
        env: Object.keys(body.env),
        ...connection,
      }
    : {
        transport: "http",
        url: body.url,
        headers: body.oauth ? {} : body.headers,
        ...(body.oauth && { browserSignIn: true as const }),
        bearerToken: body.bearerToken !== undefined,
        ...connection,
      };
}

/** What a stored file turned out to hold: a body, or the reason it is not one. */
export type McpServerVerdict =
  | { kind: "ok"; body: McpServerBody }
  | { kind: "malformed"; reason: string };

/** A server KeepDeck ships, as a surface shows it: not up yet (its gate is
 * closed), or handed to each pane at spawn with a secret of that pane's own.
 * There is no one command to show then: every pane's names its own pane, and
 * one that names none is refused. */
export type BundledMcpState = "pending" | "perPane";

const malformed = (reason: string): McpServerVerdict => ({ kind: "malformed", reason });


/** A required non-empty string field, or the reason it is not one. */
function requiredText(
  raw: Record<string, unknown>,
  field: string,
): { value: string } | { reason: string } {
  const value = raw[field];
  if (typeof value !== "string" || value.trim() === "") {
    return { reason: `"${field}" must be a non-empty string` };
  }
  return { value };
}

/** An optional string→string map, absent meaning empty. */
function stringMap(
  raw: Record<string, unknown>,
  field: string,
): { value: Record<string, string> } | { reason: string } {
  const value = raw[field];
  if (value === undefined) return { value: {} };
  if (!isStringRecord(value)) {
    return { reason: `"${field}" must be an object of strings` };
  }
  return { value: { ...value } };
}

/** The keys a body may carry, per transport — anything else is refused. */
const KNOWN_KEYS: Record<McpServerBody["transport"], readonly string[]> = {
  stdio: ["transport", "command", "args", "env", "shareConnection"],
  http: ["transport", "url", "headers", "bearerToken", "shareConnection"],
};

/** The stored shape in words, DERIVED from the keys the codec accepts — for
 * whoever has to explain it (a command's argument description). A prose copy
 * of the key lists would keep teaching the old shape the day one changed. */
export const MCP_SPEC_SHAPE = keyList<typeof KNOWN_KEYS>()(["stdio", "http"])
  .map(
    (transport) =>
      `{${KNOWN_KEYS[transport]
        .map((key) => (key === "transport" ? `"transport":"${transport}"` : `"${key}":…`))
        .join(",")}}`,
  )
  .join(" or ");

/**
 * Read a stored file. Strict: a transport this build does not know, a field
 * of the wrong type, or a key no renderer would carry all make the file
 * malformed — with the reason, so the user can fix the file by hand.
 */
export function parseMcpServerFile(content: string): McpServerVerdict {
  let raw: unknown;
  try {
    raw = JSON.parse(content);
  } catch {
    // The parser's own message is NOT repeated: V8 quotes the bytes around
    // the error, and in this file those bytes may be a credential — the
    // reason travels into the log and out through a command.
    return malformed("not valid JSON");
  }
  if (!isJsonRecord(raw)) return malformed("the file must hold a JSON object");
  const transport = raw.transport;
  if (transport !== "stdio" && transport !== "http") {
    return malformed('"transport" must be "stdio" or "http"');
  }
  const unknown = Object.keys(raw).find((key) => !(transport === "http" && key === "oauth") && !KNOWN_KEYS[transport].includes(key));
  if (unknown !== undefined) return malformed(`unknown field "${unknown}"`);
  if (raw.shareConnection !== undefined && typeof raw.shareConnection !== "boolean") {
    return malformed('"shareConnection" must be a boolean');
  }
  const connection = mcpConnectionOptions(raw.shareConnection);

  if (transport === "stdio") {
    const command = requiredText(raw, "command");
    if ("reason" in command) return malformed(command.reason);
    // Absent means none; `null` is a wrong type like any other.
    const args = raw.args === undefined ? [] : raw.args;
    if (!Array.isArray(args) || !args.every((a) => typeof a === "string")) {
      return malformed('"args" must be an array of strings');
    }
    const env = stringMap(raw, "env");
    if ("reason" in env) return malformed(env.reason);
    return {
      kind: "ok",
      body: { transport, command: command.value, args: [...args], env: env.value, ...connection },
    };
  }

  const url = requiredText(raw, "url");
  if ("reason" in url) return malformed(url.reason);
  const headers = stringMap(raw, "headers");
  if ("reason" in headers) return malformed(headers.reason);
  const token = raw.bearerToken;
  if (token !== undefined && (typeof token !== "string" || token === "")) {
    return malformed('"bearerToken" must be a non-empty string');
  }
  if (raw.oauth !== undefined && (typeof raw.oauth !== "string" || !raw.oauth.trim())) {
    return malformed('"oauth" must be a non-empty reference');
  }
  const body: McpHttpBody = {
    ...(typeof raw.oauth === "string" ? { oauth: raw.oauth } : {}),
    transport,
    url: url.value,
    headers: headers.value,
    ...(typeof token === "string" ? { bearerToken: token } : {}),
    ...connection,
  };
  if (carriesTwoCredentials(body)) {
    return malformed(
      '"headers" carries Authorization while "bearerToken" is set — one credential per server',
    );
  }
  return { kind: "ok", body };
}

/**
 * Read a spec a caller sends — the file's codec, except for a spec that
 * leaves "shareConnection" out: on disk that means private, from a caller it
 * means "no opinion", so it takes `sharing` (the default for a new server,
 * the server's current setting for an update).
 */
export function parseMcpServerSpec(content: string, sharing: boolean): McpServerVerdict {
  const verdict = parseMcpServerFile(content);
  if (verdict.kind !== "ok") return verdict;
  const raw: unknown = JSON.parse(content);
  if (verdict.body.transport === "http" && verdict.body.oauth !== undefined) {
    return malformed('unknown field "oauth"');
  }
  if (isJsonRecord(raw) && raw.shareConnection !== undefined) return verdict;
  return { kind: "ok", body: { ...verdict.body, ...mcpConnectionOptions(sharing) } };
}

/** Compose the stored file for a body: stable key order, an empty map left
 * out (a hand editor reads what matters), and a trailing newline. Assumes a
 * body [`mcpServerBodyProblem`] accepts. */
export function composeMcpServerFile(body: McpServerBody): string {
  const nonEmpty = (map: Record<string, string>) =>
    Object.keys(map).length > 0 ? map : undefined;
  const document =
    body.transport === "stdio"
      ? {
          transport: body.transport,
          command: body.command,
          args: body.args,
          ...(nonEmpty(body.env) ? { env: body.env } : {}),
        }
      : {
          transport: body.transport,
          url: body.url,
          ...(body.oauth !== undefined ? { oauth: body.oauth } : {}),
          ...(nonEmpty(body.headers) ? { headers: body.headers } : {}),
          ...(body.bearerToken !== undefined ? { bearerToken: body.bearerToken } : {}),
        };
  return `${JSON.stringify({ ...document, ...mcpConnectionOptions(body.shareConnection) }, null, 2)}\n`;
}
