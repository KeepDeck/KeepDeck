// @vitest-environment happy-dom
import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { afterEach, describe, expect, it } from "vitest";
import { useHost } from "../../testing/host/host";
import { startDeck, type Deck } from "../../testing/host/deck";

describe("shared services through the host", () => {
  const host = useHost();
  let deck: Deck | null = null;
  afterEach(() => {
    deck?.dispose();
    deck = null;
  });

  // Through the real launch planner, permit, command wire, PTYs and close.
  // The fixture announces a URL but opens no network listener.
  it("holds one helper for two independent shared terminals until the last close", async () => {
    const d = deck = await startDeck(host(), {
      shared: {
        service: {
          command: "node",
          args: ["-e", `
            const fs = require("node:fs");
            if (!process.env.FIXTURE_PASSWORD || process.env.KEEPDECK_BRIDGE) process.exit(1);
            fs.appendFileSync("started", "1");
            console.log(JSON.stringify({url:"http://127.0.0.1:1234"}));
            process.stdin.on("end", () => fs.writeFileSync("stopped","1")).resume();
          `],
          key: "test",
          clientFlag: "--title",
          ready: { kind: "jsonLine", field: "url", passwordEnv: "FIXTURE_PASSWORD" },
          env: [],
        },
        args: ["-e", `
          if (!process.env.FIXTURE_PASSWORD) process.exit(11);
          if (process.env.KEEPDECK_BRIDGE) process.exit(12);
          if (process.execArgv[1] !== "http://127.0.0.1:1234") process.exit(2);
          require("node:fs").appendFileSync("clients", "1");
          setInterval(() => {}, 1000);
        `],
      },
    });
    const { paneUsesSharedService } = await import("../ptyManager");
    const a = await d.addAgent({ role: "lead", asker: "user" });
    const file = (name: string) => join(host().work, name);
    const read = (name: string) => existsSync(file(name)) ? readFileSync(file(name), "utf8") : "";
    await host().until("the first client connects", () => read("clients") === "1");
    const b = await d.addAgent({ team: d.pane(a).team.teamId, role: "impl-1", asker: "user" });
    await host().until("the second client connects", () => read("clients") === "11");
    expect(read("started")).toBe("1");
    expect(paneUsesSharedService(a)).toBe(true);
    expect(paneUsesSharedService(b)).toBe(true);
    await d.closeAgent(a);
    expect(d.slot(b)).toBe("live");
    expect(read("stopped")).toBe("");
    await d.closeAgent(b);
    await host().until("last exit releases the service", () => read("stopped") === "1");
    await host().until("both slots released", () => !paneUsesSharedService(a) && !paneUsesSharedService(b));
  }, 45000);
});
