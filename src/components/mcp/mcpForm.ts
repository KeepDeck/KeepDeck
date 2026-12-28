/**
 * The server editor's FORM — the text a person types — and how it becomes
 * the draft the library takes, and back.
 *
 * Presentation, not domain: a list of arguments is one per line here and an
 * array there, an environment is `NAME=value` lines here and a map there. The
 * conversions are pure and live in this one object so the editor renders
 * strings and the machine saves drafts, and neither knows the other's shape.
 */
import {
  NEW_MCP_SERVER_SHARES_CONNECTION,
  mcpConnectionOptions,
  isValidMcpServerName,
  type McpServerDraft,
} from "../../domain/mcp";
import type { McpRow } from "./mcpRows";

/** Propose a short label only when the user leaves a new URL field. */
export function suggestedName(endpoint: string): string {
  try {
    const url = new URL(endpoint);
    if (!["http:", "https:"].includes(url.protocol)) return "";
    const part = url.hostname.split(".").find((label) => !["api", "www", "mcp"].includes(label));
    return part && isValidMcpServerName(part) ? part : "";
  } catch {
    return "";
  }
}

export interface McpForm {
  name: string;
  transport: "stdio" | "http";
  shareConnection: "on" | "off";
  command: string;
  /** One argument per line. */
  args: string;
  /** One `NAME=value` per line. */
  env: string;
  url: string;
  /** One `Name: value` per line. */
  headers: string;
  oauth: string;
  originalOauth: string;
  oauthUrl: string;
  authentication: "none" | "browser" | "token" | "headers";
  bearerToken: string;
}

export const EMPTY_MCP_FORM: McpForm = {
  name: "",
  transport: "stdio",
  shareConnection: NEW_MCP_SERVER_SHARES_CONNECTION ? "on" : "off",
  command: "",
  args: "",
  env: "",
  url: "",
  headers: "",
  oauth: "",
  originalOauth: "",
  oauthUrl: "",
  authentication: "none",
  bearerToken: "",
};

/** A key/value block as lines, one pair per line. */
const linesOf = (map: Record<string, string>, sep: string): string =>
  Object.entries(map)
    .map(([key, value]) => `${key}${sep}${value}`)
    .join("\n");

/** The form for a stored draft. Both transports' fields are filled from the
 * one the draft has, so switching transport in the editor starts blank on
 * the other side rather than inheriting a stale value. */
export function formOfDraft(draft: McpServerDraft): McpForm {
  const { body } = draft;
  const form: McpForm = {
    ...EMPTY_MCP_FORM,
    name: draft.name,
    transport: body.transport,
    shareConnection: body.shareConnection ? "on" : "off",
  };
  if (body.transport === "stdio") {
    return {
      ...form,
      command: body.command,
      args: body.args.join("\n"),
      env: linesOf(body.env, "="),
    };
  }
  return {
    ...form,
    url: body.url,
    oauth: body.oauth ?? "",
    originalOauth: body.oauth ?? "",
    oauthUrl: body.oauth ? body.url : "",
    authentication: body.oauth ? "browser" : body.bearerToken ? "token" : Object.keys(body.headers).length ? "headers" : "none",
    headers: linesOf(body.headers, ": "),
    bearerToken: body.bearerToken ?? "",
  };
}

/** The form for a listed row. A file the codec could not read opens with the
 * name alone: what the user types replaces it, which is the repair. So does a
 * bundled server that is still pending — there is nothing to show yet. */
export function formOfRow(row: McpRow): McpForm {
  return row.verdict.kind === "ok"
    ? formOfDraft({ name: row.name, body: row.verdict.body })
    : { ...EMPTY_MCP_FORM, name: row.name };
}

/** What is wrong with a key/value block, or `null`: the first line that is
 * not `key<sep>value`. Blank lines are skipped, keys and values trimmed. */
export function keyValueLinesProblem(text: string, sep: "=" | ":"): string | null {
  for (const line of text.split("\n")) {
    if (line.trim() === "") continue;
    const at = line.indexOf(sep);
    if (at <= 0 || line.slice(0, at).trim() === "") return line;
  }
  return null;
}

function keyValues(text: string, sep: "=" | ":"): Record<string, string> {
  const map: Record<string, string> = {};
  for (const line of text.split("\n")) {
    if (line.trim() === "") continue;
    const at = line.indexOf(sep);
    if (at <= 0) continue;
    map[line.slice(0, at).trim()] = line.slice(at + 1).trim();
  }
  return map;
}

/** The lines of a block, blank ones dropped, each trimmed. */
const lines = (text: string): string[] =>
  text
    .split("\n")
    .map((line) => line.trim())
    .filter((line) => line !== "");

/** The draft a form describes. Assumes the form passed its verdicts — a
 * malformed key/value line is dropped here, which is why the verdict refuses
 * the save first. */
export function draftOfForm(form: McpForm): McpServerDraft {
  const connection = mcpConnectionOptions(form.shareConnection === "on");
  if (form.transport === "stdio") {
    return {
      name: form.name,
      body: {
        transport: "stdio",
        ...connection,
        command: form.command.trim(),
        args: lines(form.args),
        env: keyValues(form.env, "="),
      },
    };
  }
  const token = form.authentication === "token" ? form.bearerToken.trim() : "";
  return {
    name: form.name,
    body: {
      transport: "http",
      ...connection,
      url: form.url.trim(),
      ...(form.authentication === "browser" && form.oauth && form.oauthUrl === form.url.trim() ? { oauth: form.oauth } : {}),
      headers: keyValues(form.headers, ":"),
      ...(token !== "" ? { bearerToken: token } : {}),
    },
  };
}
