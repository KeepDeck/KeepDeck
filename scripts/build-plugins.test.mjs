import { MIN_COMPATIBLE_API_VERSION } from "@keepdeck/plugin-api";
import { spawnSync } from "node:child_process";
import {
  mkdirSync,
  mkdtempSync,
  readFileSync,
  readdirSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { afterEach, beforeEach, describe, expect, it } from "vitest";

import {
  builtinSources,
  findEntry,
  findPluginDirs,
  resolveDistRoot,
  validateManifest,
} from "./build-plugins.mjs";

const SCRIPT = fileURLToPath(new URL("./build-plugins.mjs", import.meta.url));
const REPO_ROOT = fileURLToPath(new URL("..", import.meta.url));

describe("resolveDistRoot", () => {
  it("defaults to dist/", () => {
    expect(resolveDistRoot([], {})).toBe("dist");
  });

  it("falls back to the env var when no flag is given", () => {
    expect(resolveDistRoot([], { KEEPDECK_PLUGINS_OUT: "/tmp/from-env" })).toBe(
      "/tmp/from-env",
    );
  });

  it("prefers --out-dir over the env var", () => {
    expect(
      resolveDistRoot(["--out-dir", "/tmp/from-flag"], {
        KEEPDECK_PLUGINS_OUT: "/tmp/from-env",
      }),
    ).toBe("/tmp/from-flag");
  });

  it("throws when --out-dir has no value", () => {
    expect(() => resolveDistRoot(["--out-dir"], {})).toThrow(/needs a path/);
  });
});

describe("findPluginDirs", () => {
  it("finds the real run plugin under plugins/", () => {
    expect(findPluginDirs("plugins")).toContain(join("plugins", "run"));
  });

  it("returns an empty list when the plugins root does not exist", () => {
    expect(findPluginDirs("plugins-that-do-not-exist")).toEqual([]);
  });
});

describe("findEntry", () => {
  it("finds the run plugin's src/index.tsx", () => {
    expect(findEntry(join("plugins", "run"))).toBe(
      join("plugins", "run", "src", "index.tsx"),
    );
  });

  it("throws when neither src/index.ts nor src/index.tsx exists", () => {
    const dir = mkdtempSync(join(tmpdir(), "kd-plugin-noentry-"));
    try {
      mkdirSync(join(dir, "src"));
      expect(() => findEntry(dir)).toThrow(/no src\/index\.ts or src\/index\.tsx/);
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });
});

describe("validateManifest", () => {
  it("validates the real run manifest", () => {
    const manifest = validateManifest(join("plugins", "run"));
    expect(manifest.id).toBe("keepdeck.run");
    expect(manifest.contributes.views).toEqual([{ id: "run", label: "Run" }]);
  });

  it("rejects a valid manifest from the previous API", () => {
    const dir = mkdtempSync(join(tmpdir(), "kd-plugin-incompatible-"));
    try {
      const current = validateManifest(join("plugins", "run"));
      writeFileSync(join(dir, "manifest.json"), JSON.stringify({ ...current, minApiVersion: MIN_COMPATIBLE_API_VERSION - 1 }));
      expect(() => validateManifest(dir)).toThrow(/incompatible minApiVersion/);
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });

  it("fails loudly, listing every problem, for a malformed manifest", () => {
    const dir = mkdtempSync(join(tmpdir(), "kd-plugin-badmanifest-"));
    try {
      writeFileSync(
        join(dir, "manifest.json"),
        JSON.stringify({ id: "Not Lowercase", capabilities: "nope" }),
      );
      expect(() => validateManifest(dir)).toThrow(/invalid manifest/);
      try {
        validateManifest(dir);
        throw new Error("expected validateManifest to throw");
      } catch (err) {
        // Every problem is listed in one shot — not just the first.
        const message = err instanceof Error ? err.message : String(err);
        expect(message).toMatch(/name: required/);
        expect(message).toMatch(/id: .* must be lowercase/);
        expect(message).toMatch(/capabilities: must be an array/);
      }
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });
});

// What the real build of the host and every plugin produced is checked where
// that build happens: the last step of `pnpm build` runs
// scripts/check-plugin-bundles.mjs over dist/. Nothing here builds it again.
describe("the script, with no plugins to build", () => {
  /** @type {string} */
  let distRoot;

  beforeEach(() => {
    distRoot = mkdtempSync(join(tmpdir(), "kd-plugins-dist-"));
  });

  afterEach(() => {
    rmSync(distRoot, { recursive: true, force: true });
  });

  it("rejects a missing required package before writing an index or any bundles", () => {
    const emptyRepoPluginsRoot = mkdtempSync(join(tmpdir(), "kd-no-plugins-"));
    try {
      const out = spawnSync(
        process.execPath,
        [SCRIPT, "--out-dir", distRoot],
        {
          cwd: emptyRepoPluginsRoot,
          encoding: "utf8",
        },
      );
      expect(out.status).toBe(1);
      expect(out.stderr).toContain("Missing required built-in plugin keepdeck.git");
      expect(readdirSync(distRoot)).toEqual([]);
    } finally {
      rmSync(emptyRepoPluginsRoot, { recursive: true, force: true });
    }
  });

  it("binds each id to its own source even when an optional package is absent", () => {
    const required = { source: "first", id: "keepdeck.run", required: true };
    const optional = { source: "other", id: "fixture.other", required: false };
    const dir = join(distRoot, required.source);
    mkdirSync(dir);
    writeFileSync(join(dir, "manifest.json"), readFileSync("plugins/run/manifest.json"));
    expect(builtinSources(distRoot, [required, optional])).toEqual(new Map([[required.id, dir]]));
    expect(() => builtinSources(distRoot, [optional])).toThrow(/unexpected built-in/);
    expect(() => builtinSources(distRoot, [{ ...optional, source: required.source }])).toThrow(/unexpected built-in/);
    expect(() => builtinSources(distRoot, [required, { ...optional, id: required.id }])).toThrow(/Duplicate/);
    expect(() => builtinSources(distRoot, [required, { ...optional, source: required.source }])).toThrow(/Duplicate/);
  });
});

describe("bridge exports for plugin bundles", () => {
  /** @param {string} name */
  const bridgePath = (name) =>
    join(REPO_ROOT, "src", "plugins", "bridges", name);

  it("react.js exports the hook a plugin's component actually uses", () => {
    const src = readFileSync(bridgePath("react.js"), "utf8");
    expect(src).toMatch(/\buseState\b/);
    expect(src).toMatch(/export default React/);
  });

  it("react-jsx-runtime.js exports jsx (the automatic-runtime call site)", () => {
    const src = readFileSync(bridgePath("react-jsx-runtime.js"), "utf8");
    expect(src).toMatch(/\bjsx\b/);
    expect(src).toMatch(/\bjsxs\b/);
  });

  it("react-dom-client.js exports createRoot", () => {
    const src = readFileSync(bridgePath("react-dom-client.js"), "utf8");
    expect(src).toMatch(/\bcreateRoot\b/);
  });

  it("react-dom.js shares the host's portal and synchronous render functions", async () => {
    const { default: host } = await import("react-dom");
    const bridge = await import("../src/plugins/bridges/react-dom.js");
    expect(bridge.createPortal).toBe(host.createPortal);
    expect(bridge.flushSync).toBeTypeOf("function");
    expect(bridge.flushSync).toBe(host.flushSync);
  });

  it("plugin-api.js is a plain passthrough (genuine ESM, no hand-listed names needed)", () => {
    const src = readFileSync(bridgePath("plugin-api.js"), "utf8");
    expect(src).toMatch(/export \* from ["']@keepdeck\/plugin-api["']/);
  });
});
