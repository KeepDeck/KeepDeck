import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { afterEach, describe, expect, it } from "vitest";
import {
  appVersion, compareVersions, isReleaseTag, isReleaseVersion, nextVersion, setCargoVersion, setLockVersion,
} from "./release-version.mjs";
import { TOOLS_ENV } from "./tools.test-support.mjs";

const SCRIPT = fileURLToPath(new URL("./release-version.mjs", import.meta.url));

describe("the version a release gets", () => {
  const day = new Date("2027-01-05T12:00:00Z");

  it("is the UTC day, zero-padded", () => {
    expect(nextVersion(day, ["latest", "0.41.9", "2027.01.04", ""])).toBe("2027.01.05");
    expect(nextVersion(new Date("2027-01-06T01:00:00+02:00"), [])).toBe("2027.01.05");
  });

  it("counts the day's releases by number, not by text", () => {
    expect(nextVersion(day, ["2027.01.05"])).toBe("2027.01.05.1");
    expect(nextVersion(day, ["2027.01.05.9", "2027.01.05", "2027.01.05.10"])).toBe("2027.01.05.11");
  });

  it("leaves out tags that only look like the day's", () => {
    expect(nextVersion(day, ["2027.01.05-rc", "2027.01.05.x", "2027.01.05.1.1"])).toBe("2027.01.05");
  });
});

describe("the form the app carries", () => {
  it("is three numbers without leading zeros", () => {
    expect(appVersion("2026.12.24")).toBe("2026.1224.0");
    expect(appVersion("2026.12.24.1")).toBe("2026.1224.1");
    expect(appVersion("2027.01.05")).toBe("2027.105.0");
  });

  it("keeps the order of the releases, those before the calendar included", () => {
    const releases = ["0.41.9", "2026.09.30", "2026.10.01", "2026.12.24", "2026.12.24.1", "2026.12.24.10", "2026.12.25", "2027.01.05"];
    for (const form of [releases, releases.map(appVersion)]) {
      expect([...form].reverse().sort(compareVersions)).toEqual(form);
    }
  });

  it("refuses what is no release", () => {
    for (const version of ["latest", "2026.12", "2026.12.24.0", "v0.41.9"]) {
      expect(() => appVersion(version)).toThrow(/unsupported version format/);
      expect(isReleaseTag(version)).toBe(false);
    }
  });

  it("tells a calendar version from one before it", () => {
    expect(isReleaseVersion("2026.12.24")).toBe(true);
    expect(isReleaseVersion("0.41.9")).toBe(false);
    expect(isReleaseTag("0.41.9")).toBe(true);
  });
});

const CARGO = '[package]\nname = "keepdeck"\nversion = "0.0.0"\n\n[dependencies]\ntauri = { version = "2" }\n';
const LOCK = '[[package]]\nname = "infer"\nversion = "0.16.0"\n\n[[package]]\nname = "keepdeck"\nversion = "0.0.0"\n' +
  '\n[[package]]\nname = "keepdeck-git"\nversion = "0.0.0"\n';

describe("the manifests", () => {
  it("refuses a manifest without the version it sets", () => {
    expect(() => setCargoVersion('[package]\nname = "x"\n', "1.0.0")).toThrow(/no package version/);
    expect(() => setLockVersion("", "keepdeck", "1.0.0")).toThrow(/not found/);
  });
});

describe("the script", () => {
  /** @type {string} */
  let dir;
  afterEach(() => rmSync(dir, { recursive: true, force: true }));

  /** @param {string[]} args @param {string} [input] */
  function run(args, input = "") {
    return spawnSync(process.execPath, [SCRIPT, ...args], { cwd: dir, encoding: "utf8", env: TOOLS_ENV, input });
  }
  function checkout() {
    dir = mkdtempSync(join(tmpdir(), "kd-version-"));
    mkdirSync(join(dir, "src-tauri"));
    writeFileSync(join(dir, "src-tauri/Cargo.toml"), CARGO);
    writeFileSync(join(dir, "Cargo.lock"), LOCK);
  }

  it("prints the next version from the tags it is given, and nothing else", () => {
    checkout();
    expect(run(["next"], "0.41.9\nlatest\n").stdout).toMatch(/^\d{4}\.\d{2}\.\d{2}\n$/);
  });

  it("stamps the app's own version, and no dependency's", () => {
    checkout();
    expect(run(["stamp", "2026.12.24.1"]).status).toBe(0);
    expect(readFileSync(join(dir, "src-tauri/Cargo.toml"), "utf8")).toBe(CARGO.replace("0.0.0", "2026.1224.1"));
    expect(readFileSync(join(dir, "Cargo.lock"), "utf8")).toBe(LOCK.replace("0.0.0", "2026.1224.1"));
  });

  it("stamps nothing for a version that is not a release's", () => {
    checkout();
    for (const args of [["stamp", "0.41.12"], ["stamp"], []]) expect(run(args).status).not.toBe(0);
    expect(readFileSync(join(dir, "src-tauri/Cargo.toml"), "utf8")).toBe(CARGO);
  });
});
