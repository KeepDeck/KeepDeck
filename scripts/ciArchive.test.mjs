import { spawnSync } from "node:child_process";
import { appendFileSync, chmodSync, existsSync, readFileSync, rmSync, statSync } from "node:fs";
import { join } from "node:path";
import { expect, it } from "vitest";
import { gitRepo } from "./gitRepo.test-support.mjs";
import { REPO } from "./lint/cliNames.mjs";

it("restores only executable host resources and refuses damaged or overlaid archives", () => {
  const host = "target/debug/kd-host";
  const dir = gitRepo([{ subject: "host", files: {
    [host]: "#!/bin/sh\nexit 0\n",
    "target/debug/plugins/index.json": "[]",
    "target/debug/licenses/Inter-OFL.txt": "License",
    "target/debug/deps/unrelated": "not part of the transfer",
  } }]);
  const output = join(dir, "output");
  /** @param {...string} args */
  const run = (...args) => spawnSync("bash", [join(REPO, "scripts/ci-archive.sh"), ...args], {
    cwd: dir, env: { ...process.env, RUNNER_TEMP: dir, GITHUB_OUTPUT: output }, encoding: "utf8",
  });
  const clean = () => rmSync(join(dir, "target"), { recursive: true, force: true });
  try {
    chmodSync(join(dir, host), 0o755);
    const pack = run("pack", "host");
    expect(pack.status, pack.stderr).toBe(0);
    const metadata = readFileSync(output, "utf8");
    expect(metadata).toMatch(/^sha=[a-f0-9]{40}\ndigest=[a-f0-9]{64}\n$/);
    const digest = metadata.split("digest=")[1].trim();
    expect(run("unpack", "host", digest).status).not.toBe(0);
    clean();
    expect(run("unpack", "host", digest).status).toBe(0);
    expect(statSync(join(dir, host)).mode & 0o111).not.toBe(0);
    expect(existsSync(join(dir, "target/debug/deps"))).toBe(false);
    expect(run("compare", "host", digest).status).toBe(0);
    appendFileSync(join(dir, host), "changed");
    expect(run("compare", "host", digest).status).not.toBe(0);
    clean();
    appendFileSync(join(dir, "host.tar.gz"), "corruption");
    expect(run("unpack", "host", digest).stderr).toContain("Invalid checksum");
    expect(existsSync(join(dir, host))).toBe(false);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
