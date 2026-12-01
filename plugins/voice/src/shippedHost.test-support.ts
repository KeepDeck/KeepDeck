import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { afterEach, expect } from "vitest";
import { commandsCover, readManifest } from "@keepdeck/plugin-api";
import { createFakeHost, type FakeHost } from "../../../packages/plugin-guest/src/fakeHost";

/** The manifest voice ships, read as the host reads it. By its path, not a
 * `URL`: a page's test replaces the `URL` a file is read by. */
export const SHIPPED = (() => {
  const read = readManifest(JSON.parse(readFileSync(join(dirname(fileURLToPath(import.meta.url)), "..", "manifest.json"), "utf8")));
  if (!read.ok) throw new Error(`voice's manifest does not read: ${read.errors.join("; ")}`);
  return read.manifest;
})();

const hosts: FakeHost[] = [];

/** A fake host holding the manifest voice ships. What a test made voice run
 * on it is checked against that manifest once the test is over, by
 * [`holdCommandsToTheManifest`]. */
export function shippedHost(options: { settingsValues?: Record<string, unknown> } = {}): FakeHost {
  const host = createFakeHost({ ...options, manifest: SHIPPED });
  hosts.push(host);
  return host;
}

/** Every command voice runs is one its manifest lets it run: the host's gate
 * refuses any other, and a fake host answers whatever it is asked. Called
 * once by a test file, it checks each of the file's tests. */
export function holdCommandsToTheManifest(): void {
  afterEach(() => {
    const ran = hosts.flatMap((host) => host.executedCommands.map((command) => command.id));
    hosts.length = 0;
    for (const id of ran) expect(commandsCover(SHIPPED.capabilities, id), `${id} is not in voice's manifest`).toBe(true);
  });
}
