// CI supplies the same verified host to every run. A local run builds its own.
import { accessSync, constants, statSync } from "node:fs";
import { spawnSync } from "node:child_process";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import type { TestProject } from "vitest/node";

declare module "vitest" {
  interface ProvidedContext {
    /** Where the host binary was built. */
    hostBinary: string;
    /** The stub agent's program, which the stub plugin's plans run. */
    stubAgent: string;
  }
}

export default function setup(project: Pick<TestProject, "provide">): void {
  const root = fileURLToPath(new URL("../../..", import.meta.url));
  let binary = process.env.KEEPDECK_HOST_BINARY;
  if (binary === undefined) {
    const built = spawnSync("cargo", ["build", "--locked", "--features", "host-harness", "--bin", "kd-host"], {
      cwd: join(root, "src-tauri"),
      stdio: "inherit",
    });
    if (built.status !== 0) throw new Error(`building kd-host failed (exit ${built.status ?? "signal"})`);
    binary = join(process.env.CARGO_TARGET_DIR ?? join(root, "target"), "debug", "kd-host");
  }
  accessSync(binary, constants.X_OK);
  if (!statSync(binary).isFile()) throw new Error(`expected a kd-host executable at ${binary}`);
  project.provide("hostBinary", binary);
  project.provide("stubAgent", fileURLToPath(new URL("./stubAgent.mjs", import.meta.url)));
}
