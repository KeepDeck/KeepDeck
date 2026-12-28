import { API_VERSION } from "@keepdeck/plugin-api";
import { activateCodex } from "../plugins/codex/src/index.testSupport";
import { CODEX_SERVICE } from "../plugins/codex/src/service";
import type { PluginInstall } from "../src/plugins/host/host";

export const recipeFor = (launcher: string) => ({
  ...CODEX_SERVICE, command: "node", args: [launcher, ...CODEX_SERVICE.args],
});

export type Launch = { mode: "start" | "delayed" | "native" } | { mode: "resume" | "fork"; id: string };

// Exercise the installed hooks. Substitute only the isolated launcher and
// the saved ID supplied by the test's pane recreation. Node version
// detection is suppressed so the adapter checks the actual CLI handshake.
export function fixture(launcher: string, shared: boolean, next: () => Launch): PluginInstall & { source: string } {
  const agent = activateCodex(null);
  const spawn = agent.hooks["spawn.plan"];
  const validate = agent.hooks["service.validate"];
  const connect = agent.hooks["service.connect"];
  if (!spawn || !validate || !connect) throw new Error("Missing Codex launch plan");
  return {
    source: "codex",
    manifest: {
      id: "keepdeck.codex", name: "Codex", version: "1.0.0", minApiVersion: API_VERSION, category: "cli",
      description: "Isolated Codex", capabilities: [{ kind: "exec", commands: ["node"] }],
      contributes: { agents: [{ id: "codex", label: "Codex", bin: "node", features: [
        { id: "session.new", label: "New", group: "sessions" },
        { id: "execution.yolo", label: "YOLO", group: "execution" },
        { id: "integration.mcp", label: "MCP servers", group: "integration" },
      ] }] },
    },
    load: async () => ({
      activate(ctx) {
        ctx.agents.register({
          id: "codex", label: "Codex", detect: { bin: "node" },
          ...(shared && { binding: agent.binding, status: agent.status }),
          hooks: shared ? {
            "spawn.plan": spawn,
            async "service.validate"(input) {
              await validate({ ...input, cliVersion: undefined });
            },
            async "service.connect"(input, direct) {
              const launch = next();
              const native = launch.mode === "native";
              const plan = native ? { service: { ...CODEX_SERVICE, clientFlag: "--remote" } } :
                await connect({
                  ...input, cliVersion: undefined,
                  serviceOperation: "id" in launch ? { kind: launch.mode, id: launch.id } : input.serviceOperation,
                }, direct);
              if (!plan) throw new Error("Missing shared client");
              const { service } = plan;
              const env: [string, string][] = [];
              if (native) env.push(["KD_CONTROL_NATIVE", "1"]);
              if (launch.mode === "delayed") env.push(["KD_TEST_DELAY_ACTIVATION", "1"]);
              return {
                command: "node", args: [launcher, ...direct.args], env,
                service: { ...service, command: "node", args: [launcher, ...service.args], clientArgIndex: 1 },
              };
            },
          } : {
            async "spawn.plan"(input, output) {
              await spawn({ ...input, cliVersion: "0.179.0" }, output);
              output.args.unshift(launcher);
            },
          },
        });
      },
    }),
  };
}
