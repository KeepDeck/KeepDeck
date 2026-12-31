import { describe, expect, expectTypeOf, it } from "vitest";
import {
  ARM_CAPS,
  fitsArmCaps,
  mapMcpServers,
  mcpHttpHeaders,
  readModelCatalog,
  type CwdArm,
  type McpHttpServerSpec,
  type McpServerSpec,
} from "./agents.ts";

describe("ARM_CAPS", () => {
  const file = (path: string, content: string): CwdArm => ({ kind: "file", path, content });
  const fits = (...cwd: CwdArm[]) => fitsArmCaps({ cwd });

  it("takes a set right at every cap and refuses one byte or one entry past it", () => {
    const at = (bytes: number) => "x".repeat(bytes);
    expect(fits(file(at(ARM_CAPS.PATH_MAX_BYTES), at(ARM_CAPS.CONTENT_MAX_BYTES)))).toBe(true);
    expect(fits(file(at(ARM_CAPS.PATH_MAX_BYTES + 1), ""))).toBe(false);
    expect(fits(file("a", at(ARM_CAPS.CONTENT_MAX_BYTES + 1)))).toBe(false);
    expect(fits({ kind: "symlink", path: "a", target: at(ARM_CAPS.TARGET_MAX_BYTES + 1) })).toBe(false);
    const many = (n: number) => Array.from({ length: n }, (_, i) => file(`f${i}`, ""));
    expect(fits(...many(ARM_CAPS.ENTRIES_MAX))).toBe(true);
    expect(fits(...many(ARM_CAPS.ENTRIES_MAX + 1))).toBe(false);
    const quarter = at(ARM_CAPS.TOTAL_CONTENT_MAX_BYTES / 4);
    expect(fits(file("a", quarter), file("b", quarter), file("c", quarter), file("d", quarter))).toBe(true);
    expect(fits(file("a", quarter), file("b", quarter), file("c", quarter), file("d", quarter), file("e", "x"))).toBe(false);
  });

  it("counts UTF-8 bytes, the measure the native side uses, not characters", () => {
    expect(fits(file("é".repeat(ARM_CAPS.PATH_MAX_BYTES / 2), ""))).toBe(true);
    expect(fits(file("é".repeat(ARM_CAPS.PATH_MAX_BYTES / 2 + 1), ""))).toBe(false);
  });
});

const local: McpServerSpec = {
  name: "keepdeck",
  transport: "stdio",
  command: "/bin/keepdeck",
  args: ["--mcp-shim", "/sock"],
};
const remote: McpHttpServerSpec = {
  name: "github",
  transport: "http",
  url: "https://api.githubcopilot.com/mcp/",
};

describe("readModelCatalog", () => {
  const low = { id: "low", label: "Low" };
  const alpha = { id: "alpha", label: "Alpha", version: "2", resolvedId: "alpha-2", efforts: [low], defaultEffort: "low" };
  const beta = { id: "beta", label: "Beta", efforts: [] };

  it("keeps the known fields and loses the rest", () => {
    const answer = {
      models: [{ ...alpha, apiKey: "secret", efforts: [{ ...low, budget: 1 }] }, beta],
      defaultId: "beta",
      account: "secret",
    };
    expect(readModelCatalog(answer)).toEqual({ models: [alpha, beta], defaultId: "beta" });
    expect(readModelCatalog({ models: [] })).toEqual({ models: [] });
  });

  it("carries what a model is for and what an effort does, and leaves out only a description it cannot use", () => {
    const listed = (description: unknown) => ({ models: [{ ...alpha, description, efforts: [{ ...low, description }] }] });
    expect(readModelCatalog(listed("Thinks less"))).toStrictEqual(listed("Thinks less"));
    for (const bad of [undefined, null, 7, "", "x".repeat(257)]) {
      expect(readModelCatalog(listed(bad))).toStrictEqual({ models: [alpha] });
    }
  });

  it.each<[string, unknown]>([
    ["no list", {}],
    ["an empty id", { models: [{ ...alpha, id: "" }] }],
    ["an effort without a label", { models: [{ ...alpha, efforts: [{ id: "low" }] }] }],
    ["two rows with one id", { models: [alpha, { ...beta, id: "alpha" }] }],
    ["a default effort the row has not", { models: [{ ...alpha, defaultEffort: "high" }] }],
    ["too many rows", { models: Array.from({ length: 1001 }, (_, i) => ({ ...beta, id: `m${i}` })) }],
    ["too long a text", { models: [{ ...beta, version: "x".repeat(257) }] }],
  ])("refuses %s", (_what, answer) => {
    expect(readModelCatalog(answer)).toBeNull();
  });
});

describe("mapMcpServers", () => {
  it("visits each server by its transport, in the order given", () => {
    // ORDER is part of the contract: every CLI keys its servers by name and
    // the built-in one is contributed first, so a renderer that reordered
    // would let a later entry take precedence in some CLI and not another.
    const visited = mapMcpServers([local, remote, local], {
      stdio: (server) => `stdio:${server.name}`,
      http: (server) => `http:${server.name}`,
    });
    expect(visited).toEqual(["stdio:keepdeck", "http:github", "stdio:keepdeck"]);
  });

  it("refuses a transport no visitor was written for", () => {
    // Unreachable through the type — that is the point of the `never`
    // branch — but a spec that arrived over a wire with a transport this
    // build does not know must be a loud refusal, not a silent skip.
    // The type cannot name such a spec, so the test makes one the way it
    // happens: a value held as a spec whose transport changed at run time.
    const foreign: McpServerSpec = { name: "x", transport: "stdio", command: "x", args: [] };
    Reflect.set(foreign, "transport", "grpc");
    expect(() =>
      mapMcpServers([foreign], { stdio: () => 0, http: () => 0 }),
    ).toThrow("unsupported MCP transport: grpc");
  });

  it("does not compile without an http visitor", () => {
    // The whole reason the fan-out exists: a dialect that forgets an arm is
    // stopped here, at build time, rather than emitting a config with the
    // server missing.
    expectTypeOf<{ stdio: () => number }>().not.toExtend<Parameters<typeof mapMcpServers>[1]>();
  });
});

describe("mcpHttpHeaders", () => {
  const ref = (name: string) => `\${${name}}`;

  it("folds the bearer token into Authorization in the CLI's own env syntax", () => {
    expect(mcpHttpHeaders({ bearerTokenEnv: "GH_TOKEN" }, ref)).toEqual({
      Authorization: "Bearer ${GH_TOKEN}",
    });
  });

  it("keeps literal headers beside it", () => {
    expect(
      mcpHttpHeaders(
        { headers: { "X-Org": "keepdeck" }, bearerTokenEnv: "GH_TOKEN" },
        ref,
      ),
    ).toEqual({ "X-Org": "keepdeck", Authorization: "Bearer ${GH_TOKEN}" });
  });

  it("lets the bearer win over a literal Authorization header", () => {
    // Two spellings of one credential would otherwise reach the CLI in
    // whichever order the map happened to keep.
    expect(
      mcpHttpHeaders(
        { headers: { Authorization: "Basic abc" }, bearerTokenEnv: "GH_TOKEN" },
        ref,
      ),
    ).toEqual({ Authorization: "Bearer ${GH_TOKEN}" });
  });

  it("answers undefined when there is nothing to send", () => {
    // So a renderer can leave the key out rather than emit an empty map —
    // which at least one strict config schema would refuse.
    expect(mcpHttpHeaders({}, ref)).toBeUndefined();
    expect(mcpHttpHeaders({ headers: {} }, ref)).toBeUndefined();
  });
});
