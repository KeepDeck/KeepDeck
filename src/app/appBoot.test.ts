import { readFileSync } from "node:fs";
import { join } from "node:path";
import { beforeEach, describe, expect, it, vi } from "vitest";

const catalog = vi.hoisted(() => {
  let arrive: () => void = () => {};
  return {
    first: new Promise<void>((resolve) => {
      arrive = resolve;
    }),
    arrive: () => arrive(),
    refuse: null as Error | null,
  };
});
vi.mock("./roleCatalogManager", () => ({
  initRoleCatalog: () => (catalog.refuse ? Promise.reject(catalog.refuse) : catalog.first),
}));
const usage = vi.hoisted(() => ({ history: vi.fn(() => Promise.resolve()) }));
vi.mock("./usageHistoryManager", () => ({ initUsageHistory: usage.history }));

import { bootRuntime } from "./appBoot";

describe("bootRuntime", () => {
  const made = {};

  beforeEach(() => {
    usage.history.mockClear();
  });

  it("makes the runtime only once the first catalog is in", async () => {
    const make = vi.fn(() => made);
    const booted = bootRuntime(make);
    await Promise.resolve();
    await Promise.resolve();
    expect(make).not.toHaveBeenCalled();
    // The usage history waits on no role: it is asked for already.
    expect(usage.history).toHaveBeenCalledTimes(1);
    catalog.arrive();
    expect(await booted).toBe(made);
    expect(make).toHaveBeenCalledTimes(1);
  });

  it("makes no runtime when the catalog cannot be subscribed, and says why", async () => {
    catalog.refuse = new Error("no door");
    const make = vi.fn(() => made);
    await expect(bootRuntime(make)).rejects.toThrow("no door");
    expect(make).not.toHaveBeenCalled();
    catalog.refuse = null;
  });

  it("is the only way the app's entry makes its runtime and loads the usage history", () => {
    // The app's own boot runs only in the real app, which no test starts —
    // so its source is held to the one rule the host's page is tested on.
    const entry = readFileSync(join(__dirname, "..", "main.tsx"), "utf8");
    expect(entry).toContain("bootRuntime(() => createAppRuntime())");
    expect(entry.match(/createAppRuntime\(/g)).toHaveLength(1);
    expect(entry).not.toMatch(/initUsageHistory/);
  });
});
