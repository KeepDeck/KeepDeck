// @vitest-environment happy-dom
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { afterEach, describe, expect, it } from "vitest";
import { flushed } from "../../testing/host/stage";
import { useHost } from "../../testing/host/host";
import { startDeck, type Deck } from "../../testing/host/deck";
import { alive } from "../../testing/host/serviceProcess";

describe("shared services through the host", () => {
  const host = useHost();
  let deck: Deck | null = null;
  afterEach(() => {
    deck?.dispose();
    deck = null;
  });

  it("shows a failed local shared plan without launching a bare process", async () => {
    const why = "Install a compatible CLI to connect to the shared service.";
    const d = deck = await startDeck(host(), {
      spawnPlanFails: why,
      shared: {
        service: {
          command: "node",
          args: ["--version"],
          key: "no-spawn",
          clientFlag: "--title",
          ready: { kind: "jsonLine", field: "url", passwordEnv: "FIXTURE_PASSWORD" },
          env: [],
        },
      },
    });
    const pane = await d.addAgent({ role: "lead", asker: "user" });
    const failure = () => d.runtime.orchestrator.getView().planFailed[pane];
    await host().until("the plan failed", () => !!failure() && d.settled(), 15_000);
    expect(failure()?.why).toContain(why);
    expect(d.holdsPlan(pane)).toBe(false);
    expect(d.launches(pane)).toEqual([]);
  });

  it("retires both terminals on service loss and waits for an explicit new launch", async () => {
    const d = deck = await startDeck(host(), {
      shared: {
        service: {
          command: "node",
          args: ["-e", `
            const fs = require("node:fs");
            process.chdir(${JSON.stringify(host().work)});
            fs.appendFileSync("starts", "1");
            const generation = fs.statSync("starts").size;
            console.log(JSON.stringify({url:"http://127.0.0.1:1234"}));
            process.stdin.on("end", () => process.exit(0)).resume();
            setInterval(() => {
              if (generation === 1 && fs.existsSync("crash")) process.exit(23);
            }, 25);
          `],
          key: "loss",
          clientFlag: "--title",
          ready: { kind: "jsonLine", field: "url", passwordEnv: "FIXTURE_PASSWORD" },
          env: [],
        },
        args: ["-e", "setInterval(() => {}, 1000)"],
      },
    });
    const first = await d.addAgent({ role: "lead", asker: "user" });
    const team = d.pane(first).team.teamId;
    const second = await d.addAgent({ team, role: "impl-1", asker: "user" });
    await host().until("both clients are up", () => d.slot(first) === "live" && d.slot(second) === "live");
    const starts = () => readFileSync(join(host().work, "starts"), "utf8");
    expect(starts()).toBe("1");
    writeFileSync(join(host().work, "crash"), "");
    await host().until("both clients heard the loss", () => d.slot(first) === "exited" && d.slot(second) === "exited");
    expect(starts()).toBe("1");
    const third = await d.addAgent({ team, role: "impl-2", asker: "user" });
    await host().until("one new generation", () => d.slot(third) === "live");
    expect(starts()).toBe("11");
    await d.closeAgent(third);
    await d.closeAgent(second);
    await d.closeAgent(first);
  }, 45000);

  // Through the real launch planner, permit, command wire, PTYs and close.
  // The fixture announces a URL but opens no network listener.
  it("holds one helper for two independent shared terminals until the last close", async () => {
    const d = deck = await startDeck(host(), {
      shared: {
        service: {
          command: "node",
          args: ["-e", `
            const fs = require("node:fs");
            process.chdir(${JSON.stringify(host().work)});
            if (!process.env.FIXTURE_PASSWORD || process.env.KEEPDECK_BRIDGE) process.exit(1);
            fs.appendFileSync("started", process.pid + ";");
            console.log(JSON.stringify({url:"http://127.0.0.1:1234"}));
            process.stdin.resume();
          `],
          key: "test",
          clientFlag: "--title",
          ready: { kind: "jsonLine", field: "url", passwordEnv: "FIXTURE_PASSWORD" },
          env: [],
        },
      },
    });
    const { paneUsesSharedService } = await import("../ptyManager");
    const a = await d.addAgent({ role: "lead", asker: "user" });
    const file = (name: string) => join(host().work, name);
    const read = (name: string) => existsSync(file(name)) ? readFileSync(file(name), "utf8") : "";
    await host().until("the first client connects", () => d.slot(a) === "live" && !!d.pane(a).session?.id);
    await flushed(host(), d);
    await d.deckSaved();
    const b = await d.addAgent({ role: "lead", asker: "user", share: true });
    expect(d.pane(a).team.teamId).not.toBe(d.pane(b).team.teamId);
    await host().until("the second client connects", () => d.slot(b) === "live" && !!d.pane(b).session?.id);
    // One process, named once: its start is written before it is connected to.
    expect(read("started")).toMatch(/^\d+;$/);
    const service = Number.parseInt(read("started"), 10);
    expect(paneUsesSharedService(a)).toBe(true);
    expect(paneUsesSharedService(b)).toBe(true);
    expect(d.pane(a).session?.id).not.toBe(d.pane(b).session?.id);
    await host().until("the tool socket is available", () => !!d.runtime.mcp.status().socket);
    const socket = d.runtime.mcp.status().socket;
    const call = JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/call", params: { name: "workspace_list", arguments: {} } });
    async function ask(pane: string, key: string) {
      await d.type(pane, `mcp ${socket} ${file(key)} ${call}`);
      await host().until("the client received its answer", () => !!read(key));
      expect(JSON.parse(read(key))).toMatchObject({ id: 1, result: { isError: false } });
      expect(d.journal()).toContainEqual(expect.objectContaining({
        commandId: "workspace.list",
        source: expect.objectContaining({ pane: expect.objectContaining({ id: pane }) }),
      }));
    }
    await Promise.all([ask(a, "first"), ask(b, "second")]);
    await d.closeAgent(a);
    expect(d.slot(b)).toBe("live");
    expect(alive(service)).toBe(true);
    await ask(b, "after-close");
    await d.closeAgent(b);
    // Its process gone, not its own last word: the app gives it a moment
    // to end by itself, then kills it.
    await host().until("last exit releases the service", () => !alive(service), 15_000);
    await host().until("both slots released", () => !paneUsesSharedService(a) && !paneUsesSharedService(b));
  }, 45000);
});
