import { describe, expect, it } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import manifest from "../manifest.json";
import { activateCodex } from "./index.testSupport";

describe("shared Codex app-server", () => {
  const cwd = "/fixture/project with spaces";

  it("requires opt-in and a known Codex release with remote support", async () => {
    const stored: Record<string, unknown> = {};
    const agent = activateCodex(null, undefined, stored);
    const plan = present(agent.hooks["service.plan"], "service.plan");
    expect(await plan({ cwd, cliVersion: "0.156.0" })).toBeNull();
    stored.sharedServer = true;
    for (const cliVersion of [undefined, "unknown", "0.156invalid", "0.155.9"]) {
      expect(await plan({ cwd, cliVersion })).toBeNull();
    }
    for (const cliVersion of ["0.156", "0.156.0", "0.163.0", "1.0.0"]) {
      expect(await plan({ cwd, cliVersion })).toEqual({
        service: {
          key: `codex-${cliVersion}`,
          command: "codex",
          args: ["app-server", "--listen"],
          env: [],
          inheritEnv: ["CODEX_HOME"],
          ready: {
            kind: "unixSocket",
            prefix: "unix://",
            probe: {
              kind: "webSocket",
              method: "initialize",
              params: JSON.stringify({ clientInfo: { name: "keepdeck", title: "KeepDeck", version: manifest.version } }),
              resultField: "userAgent",
              then: "initialized",
            },
          },
          clientFlag: "--remote",
        },
        args: ["--cd", cwd],
      });
    }
    stored.sharedServer = false;
    expect(await plan({ cwd, cliVersion: "0.163.0" })).toBeNull();
  });
});
