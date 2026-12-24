import { describe, expect, it } from "vitest";
import { routeMcp } from "./routeMcp";
import type { McpAccess } from "./plan";

const entries: McpAccess["entries"] = [
  { spec: { name: "keepdeck", transport: "stdio", command: "deck", args: ["--mcp-shim", "/sock"],
    envPassthrough: ["KEEPDECK_BRIDGE"], deckSocket: { path: "/sock", client: "pane" } }, env: [] },
  { spec: { name: "one", transport: "stdio", command: "external", args: ["run"] }, env: [["KEY", "first"]] },
  { spec: { name: "two", transport: "http", url: "https://example.test", headers: { test: "header" },
    shareConnection: true, bearerTokenEnv: "KEY" }, workspace: "workspace", env: [["KEY", "second"]] },
];

describe("the host's library connections", () => {
  it("keeps each server's own settings in the host, including overlapping env names", () => {
    const { injected, library } = routeMcp(entries, true, false);
    expect(library).toEqual([
      { name: "one", transport: "stdio", command: "external", args: ["run"], env: { KEY: "first" } },
      { name: "two", workspace: "workspace", shareConnection: true, transport: "http",
        url: "https://example.test", headers: { test: "header" }, bearerToken: "second" },
    ]);
    expect(injected[0]).toBe(entries[0]);
    expect(injected.slice(1)).toEqual(["one", "two"].map((name) => ({
      spec: { name, transport: "stdio", command: "deck", args: ["--mcp-shim", "/sock", "--library", name],
        envPassthrough: ["KEEPDECK_BRIDGE"], libraryToolServer: true }, env: [],
    })));
  });
  it("keeps direct connections native unless opted in and leaves external targets alone", () => {
    const local = routeMcp(entries, false, false);
    expect(local.injected[1]).toBe(entries[1]);
    expect(local.library.map((entry) => entry.name)).toEqual(["two"]);
    expect(routeMcp(entries, false, true)).toEqual({ injected: entries, library: [] });
    expect(() => routeMcp(entries.slice(1), true, false)).toThrow("socket");
  });
});
