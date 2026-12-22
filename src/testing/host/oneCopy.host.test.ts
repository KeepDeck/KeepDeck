import { execFileSync, spawn, type ChildProcessWithoutNullStreams } from "node:child_process";
import { readdirSync, statSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, inject, it } from "vitest";
import { useHost } from "./host";

/**
 * One KeepDeck per settings folder, end to end on the app itself: a second
 * kd-host started on the home a first one holds.
 */
describe("one copy per settings folder, on the host", () => {
  const host = useHost();

  /** A second kd-host on `home`: what it says, whether it came up, and how
   * it ended. */
  function second(home: string) {
    const child: ChildProcessWithoutNullStreams = spawn(inject("hostBinary"), [], {
      env: { ...process.env, KEEPDECK_HOME: home },
      stdio: ["pipe", "pipe", "pipe"],
    });
    let said = "";
    let ready = false;
    child.stderr.on("data", (chunk: Buffer) => (said += chunk.toString()));
    child.stdout.on("data", (chunk: Buffer) => {
      if (chunk.toString().includes('"ready":true')) ready = true;
    });
    const exited = new Promise<number | null>((resolve) => child.once("exit", (code) => resolve(code)));
    return { child, said: () => said, ready: () => ready, exited };
  }

  /** Every file under `root`, with its size and when it last changed. A name
   * gone by the time it is looked at is not there: an atomic write's
   * temporary file, listed a moment before it is renamed over its own. */
  function tree(root: string): Record<string, string> {
    const files: Record<string, string> = {};
    for (const name of readdirSync(root, { recursive: true, encoding: "utf8" })) {
      const stat = statSync(join(root, name), { throwIfNoEntry: false });
      if (stat?.isFile()) files[name] = `${String(stat.size)}@${String(stat.mtimeMs)}`;
    }
    return files;
  }

  /** `run` while the first copy is stopped: it keeps its lock and writes
   * nothing, whatever its boot still owes the disk. */
  async function whileStopped(run: () => Promise<void>): Promise<void> {
    const pid = host().pid();
    process.kill(pid, "SIGSTOP");
    try {
      await host().until("the first copy is stopped", () =>
        execFileSync("ps", ["-o", "state=", "-p", String(pid)], { encoding: "utf8" }).trim().startsWith("T"));
      await run();
    } finally {
      process.kill(pid, "SIGCONT");
    }
  }

  it("refuses a second copy at once, names the first, and lets it write nothing", async () => {
    await whileStopped(async () => {
      const before = tree(host().home);
      const started = performance.now();
      const copy = second(host().home);
      expect(await copy.exited).toBe(3);
      expect(performance.now() - started).toBeLessThan(3_000);
      expect(copy.said()).toContain(`pid ${String(host().pid())}`);
      expect(tree(host().home)).toEqual(before);
    });
  });

  it("makes a copy that replaces a holder naming nothing wait for it, and come up once it is gone", async () => {
    // What an older build leaves in its lock: nothing.
    writeFileSync(join(host().home, "lifecycle", "lock"), "");
    const copy = second(host().home);
    // A pause, not a word: a copy that waits on the lock says nothing. It
    // must outlast the patience a holder that names itself is given (250 ms,
    // ORDINARY_PATIENCE in the lifecycle's domain/single), or a copy that gave up
    // after it would pass for one that waits.
    await new Promise((resolve) => setTimeout(resolve, 1_000));
    expect(copy.child.exitCode, copy.said()).toBeNull();
    expect(copy.ready()).toBe(false);
    process.kill(host().pid(), "SIGKILL");
    await host().until("the replacing copy comes up", () => copy.ready(), 15_000);
    copy.child.stdin.end();
    expect(await copy.exited).toBe(0);
  });
});
