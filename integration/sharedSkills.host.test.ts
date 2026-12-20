// @vitest-environment happy-dom
import { copyFileSync, cpSync, mkdirSync, readFileSync, symlinkSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { join, resolve } from "node:path";
import { stripVTControlCharacters } from "node:util";
import { describe, expect, it } from "vitest";
import { useHost } from "../src/testing/host/host";
import { startDeck } from "../src/testing/host/deck";

const binary = process.env.KEEPDECK_TEST_OPENCODE;

describe("OpenCode skills on a shared location", () => {
  const host = useHost();
  it.skipIf(!binary || process.platform !== "darwin")("blocks only the incompatible terminal before its first turn", async () => {
    if (!binary) return;
    const h = host();
    const d = await startDeck(h);
    const requests: string[] = [];
    const model = createServer((req, res) => {
      let raw = "";
      req.on("data", (chunk) => { raw += chunk; });
      req.on("end", () => {
        requests.push(raw);
        res.writeHead(200, { "Content-Type": "text/event-stream" });
        const chunk = { id: "chatcmpl-demo", created: 1, model: "synthetic", object: "chat.completion.chunk" };
        for (const [delta, finish_reason] of [[{ role: "assistant", content: "ok" }, null], [{}, "stop"]]) {
          res.write("data: " + JSON.stringify({ ...chunk, choices: [{ index: 0, delta, finish_reason }] }) + "\n\n");
        }
        res.end("data: [DONE]\n\n");
      });
    });
    try {
      await new Promise<void>((ready) => model.listen(0, "127.0.0.1", ready));
      const address = model.address();
      if (!address || typeof address === "string") throw new Error("Missing local model");
      const plugin = join(h.work, "plugin");
      cpSync(resolve("plugins/opencode-common/resources/keepdeck-plugin"), plugin, { recursive: true });
      const exe = join(h.work, "opencode");
      copyFileSync(binary, exe);
      const home = join(h.work, "profile");
      mkdirSync(home);
      const config = JSON.stringify({
        plugin: [plugin], enabled_providers: ["synthetic"],
        model: "synthetic/synthetic", small_model: "synthetic/synthetic",
        provider: { synthetic: {
          npm: "@ai-sdk/openai-compatible", name: "Synthetic",
          options: { baseURL: "http://127.0.0.1:" + address.port + "/v1", apiKey: "fixture" },
          models: { synthetic: { name: "Synthetic", limit: { context: 65536, output: 2000 } } },
        } },
      });
      const starts = join(h.work, "starts");
      const launcher = join(h.work, "fixture.cjs");
      const alias = join(h.trees, "project-alias");
      symlinkSync(h.work, alias);
      for (const name of ["first", "different"]) {
        const path = join(h.work, "staging", name, "skills", "test");
        mkdirSync(path, { recursive: true });
        writeFileSync(join(path, "SKILL.md"), "---\ndescription: staged-" + name + "\n---\nTest\n");
      }
      await h.until("MCP listening", () => !!d.runtime.mcp.status().socket);
      writeFileSync(launcher, `
        const fs = require("node:fs");
        const args = process.argv.slice(2);
        const env = {
          PATH: "/usr/bin:/bin", OPENCODE_CONFIG_CONTENT: ${JSON.stringify(config)},
          TERM: "xterm-256color", HOME: ${JSON.stringify(home)}, TMPDIR: ${JSON.stringify(home)},
          OPENCODE_DISABLE_MODELS_FETCH: "1", OPENCODE_DISABLE_AUTOUPDATE: "1",
          OPENCODE_PASSWORD: process.env.OPENCODE_PASSWORD,
          OPENCODE_KEEPDECK_CHANNEL: process.env.OPENCODE_KEEPDECK_CHANNEL,
        };
        if (args[0] === "serve") {
          fs.appendFileSync(${JSON.stringify(starts)}, "S");
        } else {
          const key = fs.readFileSync(${JSON.stringify(starts)}, "utf8").includes("T") ? "different" : "first";
          fs.appendFileSync(${JSON.stringify(starts)}, "T");
          env.OPENCODE_KEEPDECK_SKILLS = JSON.stringify({
            cwd: key === "first" ? process.cwd() : ${JSON.stringify(alias)},
            dir: require("node:path").join(process.cwd(), "staging", key, "skills"),
          });
          env.KEEPDECK_BRIDGE = process.env.KEEPDECK_BRIDGE;
          env.KEEPDECK_OPENCODE_DECK = JSON.stringify({path:${JSON.stringify(d.runtime.mcp.status().socket)}});
        }
        const sandbox = "(version 1)(allow default)(deny network-outbound)(allow network-outbound (remote ip \\"localhost:*\\") (remote unix-socket))";
        process.execve("/usr/bin/sandbox-exec", ["sandbox-exec","-p",sandbox,${JSON.stringify(exe)}, ...args], env);
      `);
      d.stub.shared = {
        command: "node", args: [launcher],
        service: {
          key: "skills-fixture", command: "node", env: [],
          args: [launcher, "serve", "--stdio", "--hostname", "127.0.0.1", "--port", "0"],
          ready: { kind: "jsonLine", field: "url", passwordEnv: "OPENCODE_PASSWORD", probe: "tcp" },
          channelEnv: "OPENCODE_KEEPDECK_CHANNEL", clientFlag: "--server", clientArgIndex: 1,
        },
      };
      const a = await d.addAgent({ role: "lead", asker: "user" });
      await h.until("first TUI", () => d.output(a).includes("Synthetic"), 35000);
      const b = await d.addAgent({ role: "impl-1", team: d.pane(a).team.teamId, asker: "user" });
      const screen = () => stripVTControlCharacters(d.output(b));
      await h.until("skill conflict", () => screen().includes("worktree"), 35000);
      expect(screen()).toContain("different KeepDeck skills");
      await d.type(b, "rejected-probe");
      await h.until("incompatible client exits after dismissing alert", () => d.slot(b) === "exited", 15000);
      await d.type(a, "allowed-probe");
      await h.until("original terminal keeps its skills", () =>
        requests.some((text) => text.includes("allowed-probe") && text.includes("staged-first")), 15000);
      expect(requests.join("")).not.toMatch(/staged-different|rejected-probe/);
      expect(readFileSync(starts, "utf8")).toBe("STT");
      await d.closeAgent(a);
    } finally {
      model.closeAllConnections();
      model.close();
      d.dispose();
    }
  }, 110000);
});
