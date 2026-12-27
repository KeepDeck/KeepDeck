import { API_VERSION } from "./version.ts";
import { describe, expect, it } from "vitest";
import {
  declaredAgentBins,
  probeableAgentBins,
  readManifest,
} from "./manifest.ts";

/** A fully-populated valid manifest — the golden shape. */
const GOLDEN = {
  id: "dev.example-preview",
  name: "Preview",
  version: "1.0.0",
  minApiVersion: API_VERSION,
  description: "Preview localhost in a view",
  capabilities: [
    { kind: "exec", commands: ["pnpm", "npm"] },
    { kind: "fs", scope: "workspace" },
    { kind: "git", scope: "workspace" },
    { kind: "net", domains: ["localhost"] },
    {
      kind: "legacyDownloads",
      migrations: [{ source: "models", target: "models", stripSingleRoots: true }],
    },
    { kind: "ports" },
    { kind: "open" },
    { kind: "commands", execute: ["agent.*", "workspace.switch"] },
  ],
  contributes: {
    views: [{ id: "preview", label: "Preview" }],
    topBarActions: [{ id: "open", label: "Open preview" }],
    fileOpeners: [{ id: "peek", label: "Preview peek" }],
    overlays: [{ id: "viewer", label: "Preview viewer" }],
    commands: [{ id: "refresh", label: "Refresh the preview" }],
    settings: true,
  },
};

describe("readManifest", () => {
  it("accepts the golden manifest verbatim", () => {
    const result = readManifest(GOLDEN);
    expect(result).toEqual({
      ok: true,
      manifest: {
        id: "dev.example-preview",
        name: "Preview",
        version: "1.0.0",
        minApiVersion: API_VERSION,
        category: "deck",
        description: "Preview localhost in a view",
        capabilities: GOLDEN.capabilities,
        contributes: GOLDEN.contributes,
      },
    });
  });

  it("refuses duplicate view ids and the old declaration on a current plugin", () => {
    const [view] = GOLDEN.contributes.views;
    for (const contributes of [{ views: [view, view] }, { dockTabs: [view] }]) {
      expect(readManifest({ ...GOLDEN, contributes }).ok).toBe(false);
    }
    const old = readManifest({ ...GOLDEN, minApiVersion: 97, contributes: { dockTabs: [view] } });
    expect(old.ok && old.manifest.id).toBe(GOLDEN.id);
  });

  it("reserves the generated __main__.html entry for the logic realm", () => {
    const result = readManifest({
      ...GOLDEN,
      contributes: { views: [{ id: "__main__", label: "Panel" }] },
    });
    expect(result).toEqual({
      ok: false,
      errors: [expect.stringMatching(/contributes\.views.*__main__.*reserved/)],
    });
  });

  it("carries experimental only when explicitly true", () => {
    const on = readManifest({ ...GOLDEN, experimental: true });
    expect(on.ok && on.manifest.experimental).toBe(true);
    // Absent or any non-true value = stable (the key is omitted).
    for (const value of [undefined, false, "yes", 1]) {
      const r = readManifest({ ...GOLDEN, experimental: value });
      expect(r.ok && "experimental" in r.manifest).toBe(false);
    }
  });

  describe("category", () => {
    it("accepts explicit values (the golden default is pinned above)", () => {
      const cli = readManifest({
        ...GOLDEN,
        category: "cli",
        contributes: { agents: [{ id: "claude", label: "Claude Code", features: [] }] },
      });
      expect(cli.ok && cli.manifest.category).toBe("cli");
      const deck = readManifest({ ...GOLDEN, category: "deck" });
      expect(deck.ok && deck.manifest.category).toBe("deck");
    });

    it("rejects unknown categories", () => {
      const result = readManifest({ ...GOLDEN, category: "theme" });
      expect(result.ok).toBe(false);
      if (!result.ok)
        expect(result.errors.some((e) => e.startsWith("category:"))).toBe(true);
    });

    it("bounds the contribution surface by category", () => {
      // A cli plugin may not contribute deck chrome — all four kinds.
      const cli = readManifest({
        ...GOLDEN,
        category: "cli",
        contributes: {
          ...GOLDEN.contributes,
          paneActions: [{ id: "pa", label: "PA" }],
        },
      });
      expect(cli.ok).toBe(false);
      if (!cli.ok) {
        for (const kind of [
          "views",
          "topBarActions",
          "paneActions",
          "fileOpeners",
          "overlays",
        ]) {
          expect(cli.errors).toContain(
            `contributes.${kind}: a "cli" plugin contributes agents, not deck chrome`,
          );
        }
      }
      // …and a deck plugin may not sneak in an agent.
      const deck = readManifest({
        ...GOLDEN,
        contributes: {
          ...GOLDEN.contributes,
          agents: [{ id: "claude", label: "Claude Code" }],
        },
      });
      expect(deck.ok).toBe(false);
      if (!deck.ok)
        expect(deck.errors).toContain(
          'contributes.agents: requires category "cli"',
        );
    });
  });

  it("accepts a minimal manifest and defaults the optional parts", () => {
    const result = readManifest({
      id: "keepdeck.run",
      name: "Run",
      version: "0.1.0",
      minApiVersion: API_VERSION,
    });
    expect(result).toEqual({
      ok: true,
      manifest: {
        id: "keepdeck.run",
        name: "Run",
        version: "0.1.0",
        minApiVersion: API_VERSION,
        category: "deck",
        capabilities: [],
        contributes: {},
      },
    });
  });

  it("rejects a non-object outright", () => {
    expect(readManifest("nope")).toEqual({
      ok: false,
      errors: ["manifest must be a JSON object"],
    });
  });

  it("rejects a name that could forge trust: overlong, control/bidi chars, or the app's own", () => {
    const base = {
      id: "x.y",
      version: "1.0.0",
      minApiVersion: API_VERSION,
      category: "deck",
      capabilities: [],
      contributes: {},
    };
    const errorFor = (name: string) => {
      const result = readManifest({ ...base, name });
      return result.ok ? null : result.errors.join("; ");
    };
    expect(errorFor("n".repeat(41))).toContain("longer than 40");
    expect(errorFor("Git\nTools")).toContain("control or bidi");
    expect(errorFor("Git‮Tools")).toContain("control or bidi");
    expect(errorFor("KeepDeck")).toContain("impersonates the app");
    expect(errorFor(" keepdeck ")).toContain("impersonates the app");
    // The boundary cases stay legal.
    expect(errorFor("n".repeat(40))).toBeNull();
    expect(errorFor("KeepDeck Git Tools")).toBeNull();
  });

  it("collects every error instead of stopping at the first", () => {
    const result = readManifest({
      id: "Bad_Id",
      name: "  ",
      version: "1.2",
      minApiVersion: "x",
    });
    expect(result.ok).toBe(false);
    if (result.ok) return;
    expect(result.errors).toHaveLength(4);
    expect(result.errors[0]).toContain("Bad_Id");
  });

  it("accepts an fsWrite capability with declared prefixes", () => {
    const result = readManifest({
      ...GOLDEN,
      capabilities: [{ kind: "fsWrite", paths: ["~/.claude/projects"] }],
    });
    expect(result.ok).toBe(true);
    if (!result.ok) return;
    expect(result.manifest.capabilities).toEqual([
      { kind: "fsWrite", paths: ["~/.claude/projects"] },
    ]);
  });

  it("accepts the paramless clipboard capabilities", () => {
    const result = readManifest({
      ...GOLDEN,
      capabilities: [{ kind: "clipboardWrite" }, { kind: "clipboardRead" }],
    });
    expect(result.ok).toBe(true);
    if (!result.ok) return;
    expect(result.manifest.capabilities).toEqual([
      { kind: "clipboardWrite" },
      { kind: "clipboardRead" },
    ]);
  });

  it("fails closed on an unknown capability kind", () => {
    const result = readManifest({
      ...GOLDEN,
      capabilities: [{ kind: "telepathy" }],
    });
    expect(result.ok).toBe(false);
    if (result.ok) return;
    expect(result.errors[0]).toContain('unknown kind "telepathy"');
  });

  it("rejects malformed capability payloads per kind", () => {
    const cases: [unknown, string][] = [
      [{ kind: "exec", commands: [] }, "non-empty"],
      [{ kind: "exec" }, "non-empty"],
      // A wildcard grants arbitrary execution while showing the user
      // nothing to approve — the same reason `commands` refuses one.
      [{ kind: "exec", commands: ["*"] }, '"*" wildcard'],
      [{ kind: "exec", commands: ["git", "*"] }, '"*" wildcard'],
      [{ kind: "fs", scope: "disk" }, '"workspace" or "everywhere"'],
      [{ kind: "fsWrite", paths: [] }, "non-empty"],
      [{ kind: "fsWrite" }, "non-empty"],
      // A root of "/" (or the whole home) clears the write containment for
      // every absolute target — and each agent's on-disk config can define
      // hook commands, so unbounded write is execution without `exec`.
      // Consent showed it as "write inside /": honest and useless.
      [{ kind: "fsWrite", paths: ["/"] }, 'root "/"'],
      [{ kind: "fsWrite", paths: ["~/"] }, 'root "/"'],
      [{ kind: "fsWrite", paths: ["~"] }, 'root "/"'],
      // The trivial spellings canonicalize to the same roots — a literal
      // comparison would wave them through.
      [{ kind: "fsWrite", paths: ["//"] }, 'root "/"'],
      [{ kind: "fsWrite", paths: ["~//"] }, 'root "/"'],
      // One bad root poisons the list — narrowing to the good entries would
      // silently grant less than declared (and consented).
      [{ kind: "fsWrite", paths: ["~/.claude/projects", "/"] }, 'root "/"'],
      // An empty entry earns its own message: "a root is not allowed" about
      // "" sends the author hunting for a slash that isn't there.
      [{ kind: "fsWrite", paths: [""] }, "empty entry"],
      [{ kind: "fsWrite", paths: ["  "] }, "empty entry"],
      [{ kind: "sqliteReadonly", paths: [] }, "non-empty"],
      [{ kind: "sqliteReadonly" }, "non-empty"],
      [{ kind: "sqliteReadonly", paths: ["/"] }, 'root "/"'],
      [{ kind: "sqliteReadonly", paths: ["~/"] }, 'root "/"'],
      [{ kind: "sqliteReadonly", paths: [""] }, "empty entry"],
      [{ kind: "git", scope: "disk" }, '"workspace" or "everywhere"'],
      [{ kind: "git" }, '"workspace" or "everywhere"'],
      [{ kind: "net", domains: ["*.evil.com"] }, "bare hostnames"],
      [{ kind: "net", domains: [] }, "non-empty"],
      // A domain must be a bare hostname — anything carrying a CSP separator
      // or CR/LF would inject/break the realm's connect-src header.
      [{ kind: "net", domains: ["a.com; frame-src *"] }, "bare hostnames"],
      [{ kind: "net", domains: ["evil\r\nX: 1"] }, "bare hostnames"],
      [{ kind: "net", domains: ["https://a.com"] }, "bare hostnames"],
      [{ kind: "net", domains: ["a.com/path"] }, "bare hostnames"],
      [{ kind: "legacyDownloads", migrations: [] }, "non-empty"],
      [
        {
          kind: "legacyDownloads",
          migrations: [{ source: "../models", target: "models" }],
        },
        "safe relative",
      ],
      [
        {
          kind: "legacyDownloads",
          migrations: [{ source: "models", target: "models//old" }],
        },
        "safe relative",
      ],
      [{ kind: "commands", execute: [] }, "non-empty"],
      [{ kind: "commands" }, "non-empty"],
      // A bare wildcard would make consent meaningless; an undotted name
      // could never match a registry id.
      [{ kind: "commands", execute: ["*"] }, "dotted ids"],
      [{ kind: "commands", execute: ["spawn"] }, "dotted ids"],
      [{ kind: "commands", execute: ["agent.*.spawn"] }, "dotted ids"],
    ];
    for (const [cap, expected] of cases) {
      const result = readManifest({ ...GOLDEN, capabilities: [cap] });
      expect(result.ok).toBe(false);
      if (result.ok) continue;
      expect(result.errors[0]).toContain(expected);
    }
  });

  describe("env and net references", () => {
    const env = { kind: "env", names: ["TOOL_HOME", "TOOL_BASE_URL"] };
    const net = {
      kind: "net",
      domains: ["api.tool.example", { env: "TOOL_BASE_URL", default: "https://api.tool.example/v1" }],
      credentials: [
        { id: "tool", dir: { env: "TOOL_HOME", default: "~/.tool", append: "credentials" }, tokenFields: ["access_token"] },
      ],
    };
    const errorsOf = (capabilities: unknown[]) => {
      const result = readManifest({ ...GOLDEN, capabilities });
      return result.ok ? [] : result.errors;
    };

    it("keeps a declaration whole, wherever the env capability stands", () => {
      for (const capabilities of [[env, net], [net, env]]) {
        const result = readManifest({ ...GOLDEN, capabilities });
        expect(result.ok && result.manifest.capabilities).toEqual(capabilities);
      }
    });

    it("refuses a reference to a variable no env capability declares", () => {
      expect(errorsOf([net]).join(" ")).toContain("TOOL_BASE_URL is referred to but no \"env\" capability declares it");
      expect(errorsOf([{ kind: "env", names: ["TOOL_BASE_URL"] }, net]).join(" ")).toContain("TOOL_HOME is referred to");
    });

    it("refuses malformed env names, references, defaults, directories and sources", () => {
      const cases: [unknown[], string][] = [
        [[{ kind: "env", names: [] }], "non-empty"],
        [[{ kind: "env", names: ["A*"] }], "identifiers"],
        [[{ kind: "env", names: ["A=B"] }], "identifiers"],
        [[{ kind: "env", names: ["A", "A"] }], "must not repeat"],
        [[env, { ...net, domains: [{ env: "TOOL_BASE_URL", default: "api.tool.example" }] }], "http(s) URL"],
        [[env, { ...net, domains: [{ env: "TOOL_BASE_URL", default: "https://x", extra: 1 }] }], "exactly { env, default"],
        [[env, { ...net, domains: [{ env: "TOOL_BASE_URL" }] }], "exactly { env, default"],
        [[env, { ...net, credentials: [{ id: "t", dir: "relative", tokenFields: ["a"] }] }], "absolute or ~/"],
        [[env, { ...net, credentials: [{ id: "t", dir: "~/", tokenFields: ["a"] }] }], "not a root"],
        [[env, { ...net, credentials: [{ id: "t", dir: { env: "TOOL_HOME", default: "/" }, tokenFields: ["a"] }] }], "not a root"],
        [[env, { ...net, credentials: [{ id: "t", dir: { env: "TOOL_HOME", default: "~/.t", append: "../up" }, tokenFields: ["a"] }] }], '"append"'],
        [[env, { ...net, credentials: [{ id: "t", dir: "~/.t", tokenFields: [] }] }], '"tokenFields"'],
        [[env, { ...net, credentials: [{ id: "a b", dir: "~/.t", tokenFields: ["a"] }] }], "plain token"],
        [[env, net, { ...net, domains: ["b.example"] }], 'credential source "tool" is declared twice'],
      ];
      for (const [capabilities, expected] of cases) {
        expect(errorsOf(capabilities).join(" "), expected).toContain(expected);
      }
    });
  });

  describe("exec servers", () => {
    const server = {
      id: "app",
      command: "tool",
      args: ["serve"],
      handshake: { method: "initialize", params: { client: { name: "deck" } }, then: "initialized" },
      methods: ["read"],
    };
    const exec = (servers: unknown) => ({ kind: "exec", commands: ["tool"], servers });

    it("keeps a declared server whole, and an exec without servers as it was", () => {
      const result = readManifest({
        ...GOLDEN,
        capabilities: [exec([server]), { kind: "exec", commands: ["git"] }],
      });
      expect(result.ok && result.manifest.capabilities).toEqual([
        { kind: "exec", commands: ["tool"], servers: [server] },
        { kind: "exec", commands: ["git"] },
      ]);
    });

    it("refuses a server the capability's commands do not cover, or one named by path", () => {
      for (const command of ["other", "/usr/bin/tool"]) {
        const result = readManifest({ ...GOLDEN, capabilities: [exec([{ ...server, command }])] });
        expect(!result.ok && result.errors.join(" "), command).toContain("one of this capability's commands");
      }
    });

    it("never lets the handshake be a callable method", () => {
      for (const method of ["initialize", "initialized"]) {
        const result = readManifest({
          ...GOLDEN,
          capabilities: [exec([{ ...server, methods: ["read", method] }])],
        });
        expect(!result.ok && result.errors.join(" "), method).toContain("handshake is the host's");
      }
    });

    it("refuses the whole capability for any malformed server", () => {
      const cases: [unknown, string][] = [
        ["app", "must be an array"],
        [[{ ...server, id: "a b" }], "plain token"],
        [[server, server], "declared twice"],
        [[{ ...server, args: "serve" }], '"args"'],
        [[{ ...server, methods: [] }], '"methods"'],
        [[{ ...server, handshake: { then: "x" } }], '"method"'],
        [[{ ...server, handshake: { method: "init", then: "" } }], '"then"'],
      ];
      for (const [servers, expected] of cases) {
        const result = readManifest({ ...GOLDEN, capabilities: [exec(servers)] });
        expect(result.ok, expected).toBe(false);
        expect(!result.ok && result.errors.join(" "), expected).toContain(expected);
      }
    });
  });

  it("rejects a contribution id that isn't a path-safe token", () => {
    // A view id becomes `<id>.html` in the iframe URL — slashes, dots,
    // and whitespace could address a different path under the plugin origin.
    for (const bad of ["../foo", "a/b", "a.b", "a b", "tab!"]) {
      const result = readManifest({
        ...GOLDEN,
        contributes: { views: [{ id: bad, label: "X" }] },
      });
      expect(result.ok, bad).toBe(false);
    }
    const ok = readManifest({
      ...GOLDEN,
      contributes: { views: [{ id: "my-tab_2", label: "X" }] },
    });
    expect(ok.ok).toBe(true);
  });

  it("rejects contribution entries without id or label", () => {
    const result = readManifest({
      ...GOLDEN,
      contributes: { views: [{ id: "", label: "X" }] },
    });
    expect(result.ok).toBe(false);
    if (result.ok) return;
    expect(result.errors[0]).toContain("contributes.views[0]");
  });

  it("rejects id shapes outside the lowercase dotted grammar", () => {
    for (const bad of ["Run", "1run", "run..tab", "-run", "run_", "run."]) {
      const result = readManifest({ ...GOLDEN, id: bad });
      expect(result.ok, bad).toBe(false);
    }
    for (const good of ["run", "keepdeck.run", "a-b.c-d", "x0.y1"]) {
      const result = readManifest({ ...GOLDEN, id: good });
      expect(result.ok, good).toBe(true);
    }
  });
});

describe("agent contribution bins", () => {
  const CLI = {
    ...GOLDEN,
    category: "cli",
    capabilities: [{ kind: "exec", commands: ["claude"] }],
    contributes: {
      agents: [{ id: "claude", label: "Claude Code", bin: "claude", features: [] }],
    },
  };

  it("accepts a declared bin and exposes it through declaredAgentBins", () => {
    const result = readManifest(CLI);
    expect(result.ok).toBe(true);
    if (!result.ok) return;
    expect(result.manifest.contributes.agents).toEqual([
      { id: "claude", label: "Claude Code", bin: "claude", features: [] },
    ]);
    expect(declaredAgentBins(result.manifest)).toEqual(["claude"]);
  });

  it("keeps an unconsented bin out of the probe, but not out of the gate", () => {
    // Two questions, two answers. A version probe RUNS the program — at boot,
    // before activation, for a plugin the user may have installed and never
    // enabled — so it needs the same `exec` capability a session spawn needs.
    // Asking whether a NAME resolves on the PATH runs nothing, and the
    // availability gate must see every declared bin: filtering it there would
    // quietly activate a plugin whose CLI is absent and let it contribute an
    // agent that cannot start.
    const result = readManifest({
      ...CLI,
      capabilities: [{ kind: "exec", commands: ["claude"] }],
      contributes: {
        agents: [
          { id: "claude", label: "Claude Code", bin: "claude", features: [] },
          { id: "sneaky", label: "Sneaky", bin: "curl", features: [] },
        ],
      },
    });
    expect(result.ok).toBe(true);
    if (!result.ok) return;
    expect(declaredAgentBins(result.manifest)).toEqual(["claude", "curl"]);
    expect(probeableAgentBins(result.manifest)).toEqual(["claude"]);
  });

  it("rejects a bin that is not a plain program name", () => {
    for (const bad of ["../kimi", "a/b", "a b", "kimi!", ""]) {
      const result = readManifest({
        ...CLI,
        contributes: { agents: [{ id: "claude", label: "Claude Code", bin: bad }] },
      });
      expect(result.ok, JSON.stringify(bad)).toBe(false);
      if (result.ok) continue;
      expect(result.errors[0]).toContain("contributes.agents[0]");
    }
  });

  it("an agent without a bin stays valid and yields no availability input", () => {
    const result = readManifest({
      ...CLI,
      contributes: { agents: [{ id: "claude", label: "Claude Code", features: [] }] },
    });
    expect(result.ok).toBe(true);
    if (!result.ok) return;
    expect(declaredAgentBins(result.manifest)).toEqual([]);
  });

  it("reports every entry's problems in one pass, even past an invalid sibling", () => {
    // Entry 0 drops on its bad id; entry 1's bad bin must STILL be read from
    // entry 1 — a two-pass index join would lose it behind the drop.
    const result = readManifest({
      ...CLI,
      contributes: {
        agents: [
          { id: "!bad", label: "Broken" },
          { id: "kimi", label: "Kimi", bin: "a/b" },
        ],
      },
    });
    expect(result.ok).toBe(false);
    if (result.ok) return;
    expect(result.errors.some((e) => e.includes("contributes.agents[0]"))).toBe(true);
    expect(result.errors.some((e) => e.includes("contributes.agents[1]"))).toBe(true);
  });

  it("rejects duplicate agent ids within one manifest", () => {
    const result = readManifest({
      ...CLI,
      contributes: {
        agents: [
          { id: "claude", label: "Claude Code", bin: "claude" },
          { id: "claude", label: "Claude Alternate", bin: "claude" },
        ],
      },
    });
    expect(result.ok).toBe(false);
    if (!result.ok) {
      expect(result.errors).toContain(
        'contributes.agents[1].id: duplicate agent "claude"',
      );
    }
  });
});

describe("CLI agent features", () => {
  const FEATURED_CLI = {
    ...GOLDEN,
    minApiVersion: 30,
    category: "cli",
    capabilities: [{ kind: "exec", commands: ["codex"] }],
    contributes: {
      agents: [
        {
          id: "codex",
          label: "Codex",
          bin: "codex",
          features: [
            {
              id: "session.resume",
              label: "Resume saved sessions",
              group: "sessions",
              description: "Continue a conversation from its recorded state.",
            },
            {
              id: "target.remote",
              label: "Remote targets",
              group: "execution",
              parameters: { schemes: ["ws", "wss"], experimental: false },
            },
          ],
        },
      ],
    },
  };

  it("preserves self-describing generic features and shallow parameters", () => {
    const result = readManifest(FEATURED_CLI);
    expect(result.ok).toBe(true);
    if (!result.ok) return;
    expect(result.manifest.contributes.agents?.[0]?.features).toEqual(
      FEATURED_CLI.contributes.agents[0].features,
    );
  });

  it("requires the single feature declaration on every CLI agent", () => {
    const result = readManifest({
      ...FEATURED_CLI,
      contributes: {
        agents: [{ id: "codex", label: "Codex", bin: "codex" }],
      },
    });
    expect(result.ok).toBe(false);
    if (result.ok) return;
    expect(result.errors).toContain(
      "contributes.agents[0].features: required",
    );
  });

  it("rejects duplicate, unsafe, and malformed feature declarations", () => {
    const cases: [unknown, string][] = [
      [
        [
          { id: "session.resume", label: "Resume" },
          { id: "session.resume", label: "Again" },
        ],
        "duplicate feature",
      ],
      [[{ id: "Session Resume", label: "Resume" }], "lowercase segments"],
      [[{ id: "session.resume", label: "Resume\nforged" }], "safe non-empty"],
      [
        [
          {
            id: "target.remote",
            label: "Remote",
            parameters: { schemes: [{ nested: true }] },
          },
        ],
        "JSON scalar",
      ],
    ];
    for (const [features, expected] of cases) {
      const result = readManifest({
        ...FEATURED_CLI,
        contributes: {
          agents: [
            {
              ...FEATURED_CLI.contributes.agents[0],
              features,
            },
          ],
        },
      });
      expect(result.ok).toBe(false);
      if (result.ok) continue;
      expect(result.errors.join("; ")).toContain(expected);
    }
  });
});
