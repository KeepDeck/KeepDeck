import { spawnSync } from "node:child_process";
import { appendFileSync, chmodSync, copyFileSync, cpSync, existsSync, mkdtempSync, readFileSync, rmSync, statSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterAll, afterEach, beforeAll, describe, expect, it } from "vitest";
import { gitRepo } from "./gitRepo.test-support.mjs";
import { REPO } from "./lint/cliNames.mjs";
import { TOOLS_ENV } from "./tools.test-support.mjs";

const HOST = "target/debug/kd-host";

/** @param {string} dir @param {...string} args */
const archive = (dir, ...args) => spawnSync("bash", [join(REPO, "scripts/ci-archive.sh"), ...args], {
  cwd: dir, env: { ...TOOLS_ENV, RUNNER_TEMP: dir, GITHUB_OUTPUT: join(dir, "output") }, encoding: "utf8",
});

describe("the host's archive between CI jobs", () => {
  /** The checkout that built the host and packed it: only read from here on.
   * @type {string} */
  let builder;
  /** @type {ReturnType<typeof archive>} */
  let pack;
  /** @type {string} */
  let digest;
  beforeAll(() => {
    builder = gitRepo([{ subject: "host", files: {
      [HOST]: "#!/bin/sh\nexit 0\n",
      "target/debug/plugins/index.json": "[]",
      "target/debug/licenses/Inter-OFL.txt": "License",
      "target/debug/deps/unrelated": "not part of the transfer",
    } }]);
    chmodSync(join(builder, HOST), 0o755);
    pack = archive(builder, "pack", "host");
    digest = readFileSync(join(builder, "output"), "utf8").split("digest=")[1]?.trim();
  });
  afterAll(() => rmSync(builder, { recursive: true, force: true }));

  /** @type {string[]} */
  const scratch = [];
  afterEach(() => {
    for (const dir of scratch.splice(0)) rmSync(dir, { recursive: true, force: true });
  });

  /** Another job's folder, the archive downloaded into it. */
  function receive() {
    const dir = mkdtempSync(join(tmpdir(), "kd-archive-"));
    scratch.push(dir);
    copyFileSync(join(builder, "host.tar.gz"), join(dir, "host.tar.gz"));
    return dir;
  }

  it("names the commit it was packed at and its own digest", () => {
    expect(pack.status, pack.stderr).toBe(0);
    expect(readFileSync(join(builder, "output"), "utf8")).toMatch(/^sha=[a-f0-9]{40}\ndigest=[a-f0-9]{64}\n$/);
  });

  it("restores the host's resources and nothing else, the host still executable", () => {
    const dir = receive();
    expect(archive(dir, "unpack", "host", digest).status).toBe(0);
    expect(statSync(join(dir, HOST)).mode & 0o111).not.toBe(0);
    expect(existsSync(join(dir, "target/debug/plugins/index.json"))).toBe(true);
    expect(existsSync(join(dir, "target/debug/deps"))).toBe(false);
  });

  it("refuses to restore over what is there", () => {
    const dir = receive();
    cpSync(join(builder, "target"), join(dir, "target"), { recursive: true });
    const unpack = archive(dir, "unpack", "host", digest);
    expect(unpack.stderr).toContain("Refusing to overlay target/debug/kd-host");
    expect(unpack.status).not.toBe(0);
  });

  it("tells resources still as they were packed from changed ones", () => {
    const dir = receive();
    cpSync(join(builder, "target"), join(dir, "target"), { recursive: true });
    expect(archive(dir, "compare", "host", digest).status).toBe(0);
    appendFileSync(join(dir, HOST), "changed");
    expect(archive(dir, "compare", "host", digest).status).not.toBe(0);
  });

  it("restores nothing from a damaged archive", () => {
    const dir = receive();
    appendFileSync(join(dir, "host.tar.gz"), "corruption");
    expect(archive(dir, "unpack", "host", digest).stderr).toContain("Invalid checksum");
    expect(existsSync(join(dir, HOST))).toBe(false);
  });
});
