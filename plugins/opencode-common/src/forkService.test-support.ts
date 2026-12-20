import type { SharedClientPlan } from "@keepdeck/plugin-api";

export const forkService: SharedClientPlan["service"] = {
  key: "opencode-2.6.4",
  command: "opencode",
  args: ["serve", "--stdio", "--hostname", "127.0.0.1", "--port", "0"],
  env: [],
  ready: { kind: "jsonLine", field: "url", passwordEnv: "OPENCODE_PASSWORD", probe: "tcp" },
  clientFlag: "--server",
  handoff: "operation-1",
};
