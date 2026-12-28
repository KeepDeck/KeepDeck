import { describe, expect, it } from "vitest";
import { routeMcp, type McpRoute } from "./routeMcp";
import { composeMcpServerFile, mcpServerSummary, parseMcpServerFile, parseMcpServerSpec } from "../../domain/mcp";
import { injectableOf } from "../mcp/injectable";
import type { McpAccess } from "./plan";

const entries: McpAccess["entries"] = [
  { spec: { name: "keepdeck", transport: "stdio", command: "deck", args: ["--mcp-shim", "/sock"],
    envPassthrough: ["KEEPDECK_BRIDGE"], deckSocket: { path: "/sock", client: "pane" } }, env: [] },
  { spec: { name: "one", transport: "stdio", command: "external", args: ["run"] }, env: [["KEY", "first"]] },
  { spec: { name: "two", transport: "http", url: "https://example.test", headers: { test: "header" },
    shareConnection: true, bearerTokenEnv: "KEY" }, workspace: "workspace", env: [["KEY", "second"]] },
];

/** A local CLI of its own, in a pane that has its bridge. */
const plain: McpRoute = { bridge: true, managed: false, joined: false, remote: false };

describe("the host's library connections", () => {
  it("keeps browser credentials host-only even for an unshared endpoint", () => {
    const body = { transport: "http" as const, url: "https://example.test/mcp", headers: { Org: "private" }, oauth: "opaque" };
    const file = composeMcpServerFile(body);
    expect(parseMcpServerFile(file)).toEqual({ kind: "ok", body });
    expect(parseMcpServerSpec(file, true).kind).toBe("malformed");
    expect(parseMcpServerFile(composeMcpServerFile({ ...body, bearerToken: "x" })).kind).toBe("malformed");
    expect(mcpServerSummary(body)).toMatchObject({ browserSignIn: true, headers: {} });
    expect(mcpServerSummary(body)).not.toHaveProperty("oauth");
    const entry = injectableOf("app", body);
    const all = [...entries.slice(0, 1), entry];
    const local = routeMcp(all, plain);
    expect(local.library).toMatchObject([{ ...body, name: "app" }]);
    expect(local.injected[1]).toMatchObject({ spec: { transport: "stdio" }, env: [] });
    expect(JSON.stringify(local.injected)).not.toContain("opaque");
    expect(JSON.stringify(local.injected)).not.toContain("private");
    expect(routeMcp(all, { ...plain, remote: true }).withheld).toEqual(["app"]);
    expect(routeMcp([...entries.slice(0, 1), { ...entry, oauth: "signed-out" }], plain).withheld).toEqual(["app"]);
    expect(routeMcp([entry], plain)).toEqual({ injected: [], library: [], withheld: ["app"] });
    expect(routeMcp(all, { ...plain, bridge: false }).injected).toEqual([]);
  });

  it("keeps each server's own settings in the host, including overlapping env names", () => {
    const { injected, library } = routeMcp(entries, { ...plain, managed: true });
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
    const local = routeMcp(entries, plain);
    expect(local.injected[1]).toBe(entries[1]);
    expect(local.library.map((entry) => entry.name)).toEqual(["two"]);
    expect(routeMcp(entries, { ...plain, remote: true })).toEqual({ injected: entries, library: [], withheld: [] });
    expect(() => routeMcp(entries.slice(1), { ...plain, managed: true })).toThrow("socket");
    expect(() => routeMcp(entries.slice(1), plain)).toThrow("socket");
  });
  it("hands a CLI that takes them joined every library server as one, whatever each asks for", () => {
    const { injected, library, withheld } = routeMcp(entries, { ...plain, joined: true });
    expect(library).toEqual(routeMcp(entries, { ...plain, managed: true }).library);
    expect(injected).toEqual([entries[0], {
      spec: { name: "library", transport: "stdio", command: "deck", args: ["--mcp-shim", "/sock", "--library-joined"],
        envPassthrough: ["KEEPDECK_BRIDGE"], libraryToolServer: true }, env: [],
    }]);
    expect(withheld).toEqual([]);
    // With no library there is nothing to hand it.
    expect(routeMcp(entries.slice(0, 1), { ...plain, joined: true }).injected).toEqual(entries.slice(0, 1));
  });
  it("starts such a CLI without its library while the deck's socket is down", () => {
    expect(routeMcp(entries.slice(1), { ...plain, joined: true }))
      .toEqual({ injected: [], library: [], withheld: ["one", "two"] });
  });
  // Its clients would name no pane, and the deck would refuse their every
  // call. A server the CLI starts itself asks nobody.
  it.each([
    { cli: "a CLI of its own", over: {}, given: ["one"], withheld: ["keepdeck", "two"] },
    { cli: "a managed CLI", over: { managed: true }, given: [], withheld: ["keepdeck", "one", "two"] },
    { cli: "a CLI that takes them joined", over: { joined: true }, given: [], withheld: ["keepdeck", "one", "two"] },
    { cli: "a remote agent", over: { remote: true }, given: ["one"], withheld: ["keepdeck", "two"] },
  ])("gives a pane without a bridge only what does not go through the deck: $cli", ({ over, given, withheld }) => {
    const route = routeMcp(entries, { ...plain, bridge: false, ...over });
    expect(route.injected.map(({ spec }) => spec.name)).toEqual(given);
    expect(route.withheld).toEqual(withheld);
    expect(route.library).toEqual([]);
  });
});
