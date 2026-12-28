import { invoke } from "@tauri-apps/api/core";
import type { McpLoginRequest } from "./generated/mcp/McpLoginRequest";
import type { McpLoginResult } from "./generated/mcp/McpLoginResult";

export const mcpLogin = {
  run: (request: McpLoginRequest) => invoke<McpLoginResult>("mcp_login", { request }),
  cancel: (attempt: string) => invoke<void>("mcp_login_cancel", { attempt }),
  discard: (id: string) => invoke<void>("mcp_login_discard", { id }),
  status: (workspace: string | null, url: string, id: string) =>
    invoke<McpLoginResult>("mcp_login_status", { workspace, url, id }),
};
