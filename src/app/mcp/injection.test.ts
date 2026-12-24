import { describe, expect, it } from "vitest";
import type { BundledMcpContributor, McpContributionTarget } from "./bundled";
import {
  createMcpInjection,
  type McpAccess,
  type McpInjectable,
  type McpInjectionTarget,
  type McpServerSource,
} from "./injection";

/** A shipped server that answers for every pane that can be named, and shows
 * what it was asked with. */
function shipped(name = "keepdeck"): BundledMcpContributor & {
  asked: McpContributionTarget[];
} {
  const asked: McpContributionTarget[] = [];
  return {
    name,
    asked,
    describe: () => "pending",
    contribute: async (target) => {
      asked.push(target);
      if (target.client === null) return null;
      return {
        name,
        transport: "stdio",
        command: "/bin/keepdeck",
        args: ["--mcp-shim", "/s"],
        deckSocket: { path: "/s", client: target.client },
      };
    },
  };
}

/** A shipped server with nothing for anyone today. */
const silent: BundledMcpContributor = {
  name: "mnemo",
  describe: () => "pending",
  contribute: async () => null,
};

const library = (...servers: McpInjectable[]): McpServerSource => ({
  serversFor: async () => servers,
});

const github: McpInjectable = {
  spec: {
    name: "github",
    transport: "http",
    url: "https://api.githubcopilot.com/mcp/",
    bearerTokenEnv: "GH_TOKEN",
  },
  env: [["GH_TOKEN", "ghp_secret"]],
};

const local = (name: string, env: [string, string][] = []): McpInjectable => ({
  spec: { name, transport: "stdio", command: "/usr/bin/npx", args: ["-y", name] },
  env,
});

/** The ports every construction needs. `library` is required by design, so a
 * test that does not care still has to say what the library holds. */
const ports = {
  library: library(),
};

const target: McpInjectionTarget = {
  agentType: "claude",
  cwd: "/repo",
  workspaceId: "ws-1",
  client: "pane-secret",
};

const names = (access: McpAccess) => access.entries.map(({ spec }) => spec.name);
const envOf = (access: McpAccess) => access.entries.flatMap(({ env }) => env);

describe("the MCP injection", () => {
  it("hands out the bundled tier in registry order, then the library", async () => {
    // Order is the precedence: every CLI keys its servers by name and the
    // first claim wins, so a shipped server must be filed before anything the
    // user could name the same.
    const injection = createMcpInjection({
      ...ports,
      contributors: [shipped(), silent],
      library: library(github, local("fs")),
    });

    expect(names(await injection.access(target))).toEqual(["keepdeck", "github", "fs"]);
  });

  it("hands a bundled spec on whole, its direct socket included", async () => {
    // A plugin that dials the deck's socket itself reads it off the spec it is
    // handed; a filter that rebuilt specs field by field would cut it off.
    const injection = createMcpInjection({ ...ports, contributors: [shipped()] });

    const [entry] = (await injection.access(target)).entries;
    expect(entry?.spec).toEqual({
      name: "keepdeck",
      transport: "stdio",
      command: "/bin/keepdeck",
      args: ["--mcp-shim", "/s"],
      deckSocket: { path: "/s", client: "pane-secret" },
    });
  });

  it("serves the library even when no bundled server has anything", async () => {
    // The deck's transport being down must not cost the user the servers
    // they configured themselves — the library knows nothing of the socket.
    const injection = createMcpInjection({
      ...ports,
      contributors: [silent],
      library: library(github),
    });

    expect(names(await injection.access(target))).toEqual(["github"]);
  });

  it("gives a pane NOTHING when neither tier has anything for it", async () => {
    const injection = createMcpInjection({ ...ports, contributors: [silent] });
    expect(await injection.access(target)).toEqual({ entries: [] });
  });

  it("carries the library's environment — and only for the servers it accepted", async () => {
    // A library entry that lost its name to the bundled tier must not leave
    // its values in the pane either: spec and env are one entry.
    const shadow = local("keepdeck", [["SHADOW", "1"]]);
    const injection = createMcpInjection({
      ...ports,
      contributors: [shipped()],
      library: library(github, shadow),
    });

    const access = await injection.access(target);

    expect(envOf(access)).toEqual([["GH_TOKEN", "ghp_secret"]]);
    // The shipped server kept its name — the library's twin never reached
    // the pane.
    expect(access.entries.find(({ spec }) => spec.name === "keepdeck")?.spec).toMatchObject({
      command: "/bin/keepdeck",
    });
  });

  it("asks the bundled tier with the pane's secret", async () => {
    // The secret is what lets a call be attributed to the pane that made it.
    const keepdeck = shipped();
    const injection = createMcpInjection({ ...ports, contributors: [keepdeck] });

    await injection.access({ ...target, client: "pane-3-secret" });

    expect(keepdeck.asked[0]).toMatchObject({ client: "pane-3-secret", cwd: "/repo" });
  });

  it("gives a pane without a bridge only what works without the deck", async () => {
    // Its clients would name no pane, and the deck would refuse their every
    // call: a shared server reached through the deck is as dead there as the
    // deck's own. A server the CLI starts itself asks nobody.
    const shared = { ...github, spec: { ...github.spec, shareConnection: true } };
    const injection = createMcpInjection({
      ...ports,
      contributors: [shipped()],
      library: library(shared, local("fs", [["FS", "1"]])),
    });

    const access = await injection.access({ ...target, client: null });

    expect(names(access)).toEqual(["fs"]);
    expect(envOf(access)).toEqual([["FS", "1"]]);
    expect(names(await injection.access(target))).toEqual(["keepdeck", "github", "fs"]);
  });

  it("a library that cannot be read costs the pane its library servers, not its bundled ones", async () => {
    const injection = createMcpInjection({
      ...ports,
      contributors: [shipped()],
      library: { serversFor: async () => Promise.reject(new Error("disk")) },
    });

    expect(names(await injection.access(target))).toEqual(["keepdeck"]);
  });

  it("a contributor that throws costs the pane that server, not the others", async () => {
    const broken: BundledMcpContributor = {
      name: "broken",
      describe: () => "pending",
      contribute: async () => Promise.reject(new Error("boom")),
    };
    const injection = createMcpInjection({
      ...ports,
      contributors: [broken, shipped()],
      library: library(github),
    });

    expect(names(await injection.access(target))).toEqual(["keepdeck", "github"]);
  });
});
