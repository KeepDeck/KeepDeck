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
const usage = vi.hoisted(() => ({ history: vi.fn(() => Promise.resolve()), limits: vi.fn(), stop: vi.fn() }));
vi.mock("./usageHistoryManager", () => ({ initUsageHistory: usage.history }));
vi.mock("./usagePersistence", () => ({ initUsagePersistence: usage.limits }));

import { bootRuntime } from "./appBoot";
import { createUsageManager } from "./usageManager";

describe("bootRuntime", () => {
  const made = { usageManager: createUsageManager() };

  beforeEach(() => {
    usage.history.mockClear();
    usage.limits.mockReset().mockReturnValue(usage.stop);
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
    expect((await booted).runtime).toBe(made);
    expect(make).toHaveBeenCalledTimes(1);
  });

  it("fills the runtime's own usage store with the limits kept, and hands back the end of saving them", async () => {
    catalog.arrive();
    const { stopSavingLimits } = await bootRuntime(() => made);
    expect(usage.limits.mock.calls).toEqual([[made.usageManager]]);
    expect(stopSavingLimits).toBe(usage.stop);
  });

  it("makes no runtime when the catalog cannot be subscribed, and says why", async () => {
    catalog.refuse = new Error("no door");
    const make = vi.fn(() => made);
    await expect(bootRuntime(make)).rejects.toThrow("no door");
    expect(make).not.toHaveBeenCalled();
    catalog.refuse = null;
  });

  it("is the only way the app's entry makes its runtime and loads the usage kept", () => {
    // The app's own boot runs only in the real app, which no test starts —
    // so its source is held to the one rule the host's page is tested on.
    const entry = readFileSync(join(__dirname, "..", "main.tsx"), "utf8");
    expect(entry).toContain("bootRuntime(() => createAppRuntime())");
    expect(entry.match(/createAppRuntime\(/g)).toHaveLength(1);
    expect(entry).not.toMatch(/initUsageHistory|initUsagePersistence/);
  });
});
