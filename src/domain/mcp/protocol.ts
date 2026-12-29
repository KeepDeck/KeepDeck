import type { ArgSpec, CommandInfo, CommandResult, RawArgs } from "../commands";
import {
  CALLER_REFUSED,
  INTERNAL_ERROR,
  INVALID_PARAMS,
  INVALID_REQUEST,
  METHOD_NOT_FOUND,
  PARSE_ERROR,
  errorReply,
  resultReply,
  routableId,
} from "./jsonrpc";
import { isJsonRecord } from "@keepdeck/plugin-api";

/**
 * The MCP projection: the command registry, spoken as an MCP server. One
 * line in, at most one line out — pure over an injected port, so the whole
 * protocol is testable without a socket, a webview or a registry.
 *
 * Only protocol-level failures become JSON-RPC errors (unknown tool, bad
 * argument shape); a command that runs and FAILS is a successful tools/call
 * whose result says `isError` — that split is the MCP contract, and it is
 * what lets a client distinguish "the deck refused" from "ask differently".
 */

/** The newest protocol revision this projection implements. */
export const MCP_PROTOCOL_VERSION = "2025-06-18";

export interface McpServerIdentity {
  name: string;
  version: string;
}

/** Who is asking: the pane the socket door admitted this very line for,
 * judged in Rust by the caller's terminal and its pane's secret
 * (src-tauri/src/mcp/bridge.rs). A caller that is no pane's never reaches
 * the page. */
export interface McpCaller {
  pane: string;
  /** The admitted PTY. Older events and early discovery have no live grant. */
  session?: number | null;
  /** A service adapter attested this line for one pane. */
  viaService?: boolean;
  /** Installed only by the page pump for an already parked native call. */
  admitNative?: (wireName: string, epoch: string) => void;
}

/** The one refusal the page makes itself: the door admitted the caller, and
 * its pane left the deck while the request crossed. */
export type McpPageRefusal = "pane-gone";

/** A caller the port refused before anything was answered, with its words. */
export interface McpRefused {
  refused: McpPageRefusal;
  message: string;
}

/** The registry's commands, run as one caller's pane. */
export type McpOutcome = CommandResult | (() => CommandResult);

export interface McpBound {
  list(): CommandInfo[];
  execute(id: string, args: RawArgs): Promise<McpOutcome>;
}

/** What the projection needs from the registry: the list, and the commands
 * as one caller runs them. */
export interface McpCommandPort {
  /** The pane THIS line was admitted for, as the deck holds it now — or why
   * the deck holds it no more. Asked once per request, before anything is
   * answered. */
  bind(caller: McpCaller): McpBound | McpRefused;
}

/** A registry id as an MCP tool name: external tool-name grammars are
 * `[a-zA-Z0-9_-]` (no dots), so the namespace dots flatten to underscores.
 * The reverse mapping is never parsed back — tools/call resolves through
 * the same projection of the CURRENT list. */
export function toolNameOf(commandId: string): string {
  return commandId.replace(/\./g, "_");
}

/** JSON Schema for a command's flat argument bag. */
function schemaOf(args: ArgSpec[]): Record<string, unknown> {
  const properties: Record<string, unknown> = {};
  const required: string[] = [];
  for (const arg of args) {
    properties[arg.name] = { type: arg.type, description: arg.description };
    if (arg.required) required.push(arg.name);
  }
  return {
    type: "object",
    additionalProperties: false,
    properties,
    ...(required.length > 0 ? { required } : {}),
  };
}

/** The projected tool list plus the name→command index tools/call resolves
 * through. Two ids never flatten to one name: a segment holds neither a dot
 * nor an underscore (`isCommandId`), and the registry holds an id once. The
 * deck's own commands only: a plugin's acts for the person, and an agent is
 * never lent the person's hand. */
function projectTools(list: CommandInfo[]): {
  tools: Record<string, unknown>[];
  byName: Map<string, CommandInfo>;
} {
  const tools: Record<string, unknown>[] = [];
  const byName = new Map<string, CommandInfo>();
  for (const info of list) {
    if (info.plugin !== undefined) continue;
    const name = toolNameOf(info.id);
    byName.set(name, info);
    tools.push({
      name,
      description: info.title,
      inputSchema: schemaOf(info.args),
    });
  }
  return { tools, byName };
}


/** A guarded result or a caller-specific list is read synchronously at
 * the transport handoff, after all promise continuations have run. */
export type McpReply = string | null | (() => string);

export function readMcpReply(reply: McpReply): string | null {
  return typeof reply === "function" ? reply() : reply;
}

/**
 * Answer one MCP line. `null` means "no reply" — notifications never get
 * one. Unparseable input is treated as a failed REQUEST (parse-error reply,
 * id null): the sender clearly wanted something, and silence would cost it
 * a transport timeout instead of an answer.
 */
export async function handleMcpLine(
  port: McpCommandPort,
  identity: () => McpServerIdentity,
  line: string,
  /** The pane this line was admitted for — handed to the port's `bind`,
   * because resolving a pane is not this projection's business. */
  caller: McpCaller,
): Promise<McpReply> {
  let message: unknown;
  try {
    message = JSON.parse(line);
  } catch {
    return errorReply(line, PARSE_ERROR, "the request is not valid JSON");
  }
  if (!isJsonRecord(message)) {
    return errorReply(line, INVALID_REQUEST, "the request is not an object");
  }
  const hasId = "id" in message;
  const method = message.method;
  if (typeof method !== "string") {
    return hasId
      ? errorReply(line, INVALID_REQUEST, "the request names no method")
      : null;
  }
  const params = isJsonRecord(message.params) ? message.params : {};

  // Notifications (no id) are consumed, never answered — replying would
  // violate JSON-RPC and confuse the client's framing.
  if (!hasId) return null;
  if (routableId(message.id) === null) return errorReply(line, INVALID_REQUEST, "invalid request id");

  // Who asks is settled before anything is answered: a pane that left the
  // deck while the request crossed is refused as the socket door refuses,
  // with the same code and its own reason.
  const bound = port.bind(caller);
  if ("refused" in bound) {
    return errorReply(line, CALLER_REFUSED, bound.message, { reason: bound.refused });
  }

  switch (method) {
    case "initialize": {
      // Version negotiation per spec: echo the requested revision IF this
      // projection supports it, else answer with one it does — and it
      // implements exactly one (2025-06-18 semantics; e.g. the JSON-RPC
      // batching that 2025-03-26 requires is deliberately absent here), so
      // the honest reply is constant. Claiming an arbitrary requested
      // string would promise semantics this code refuses to speak.
      return resultReply(line, {
        protocolVersion: MCP_PROTOCOL_VERSION,
        capabilities: { tools: { listChanged: false } },
        serverInfo: identity(),
      });
    }

    case "ping":
      return resultReply(line, {});

    case "tools/list":
      return () => resultReply(line, { tools: projectTools(bound.list()).tools });

    case "tools/call": {
      const name = params.name;
      if (typeof name !== "string") {
        return errorReply(line, INVALID_PARAMS, "tools/call names no tool");
      }
      const listed = bound.list();
      const command = projectTools(listed).byName.get(name);
      if (!command) {
        // Called by name, a plugin's command is refused as such: it was
        // never offered, and saying why spares a caller the guessing.
        const plugin = listed.find((info) => info.plugin !== undefined && toolNameOf(info.id) === name)?.plugin;
        return errorReply(
          line,
          INVALID_PARAMS,
          plugin === undefined
            ? "unknown tool"
            : `"${name}" is the ${plugin} plugin's command — a plugin's command acts for the person, and is not offered to agents`,
        );
      }
      const rawArgs = params.arguments;
      if (rawArgs !== undefined && !isJsonRecord(rawArgs)) {
        return errorReply(line, INVALID_PARAMS, "arguments must be an object");
      }
      // Value types are the registry's own validation — it answers with the
      // exact problem list, which maps below.
      const args: RawArgs = rawArgs ?? {};
      let outcome: McpOutcome;
      try {
        outcome = await bound.execute(command.id, args);
      } catch {
        // The registry contract never throws; a port that does anyway is an
        // internal fault, not a tool failure.
        return errorReply(
          line,
          INTERNAL_ERROR,
          "The command could not be executed.",
        );
      }
      return typeof outcome === "function" ? () => callReply(line, outcome()) : callReply(line, outcome);
    }

    default:
      return errorReply(line, METHOD_NOT_FOUND, "unknown method");
  }
}

function callReply(line: string, outcome: CommandResult): string {
  if (outcome.ok) {
    return resultReply(line, {
      content: [{ type: "text", text: JSON.stringify(outcome.value) }],
      isError: false,
    });
  }
  // Argument problems are protocol errors; a command that ran and
  // failed is a tool result that says so.
  if (
    outcome.error.code === "invalid-args" ||
    outcome.error.code === "unknown-command"
  ) {
    return errorReply(line, INVALID_PARAMS, outcome.error.message);
  }
  return resultReply(line, {
    content: [{ type: "text", text: outcome.error.message }],
    isError: true,
  });
}
