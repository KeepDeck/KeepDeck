import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it, vi } from "vitest";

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

import { makeRuntimeOnRoles } from "./appBoot";

describe("makeRuntimeOnRoles", () => {
  it("makes the runtime only once the first catalog is in", async () => {
    const make = vi.fn(() => "runtime");
    const made = makeRuntimeOnRoles(make);
    await Promise.resolve();
    await Promise.resolve();
    expect(make).not.toHaveBeenCalled();
    catalog.arrive();
    expect(await made).toBe("runtime");
    expect(make).toHaveBeenCalledTimes(1);
  });

  it("makes no runtime when the catalog cannot be subscribed, and says why", async () => {
    catalog.refuse = new Error("no door");
    const make = vi.fn(() => "runtime");
    await expect(makeRuntimeOnRoles(make)).rejects.toThrow("no door");
    expect(make).not.toHaveBeenCalled();
    catalog.refuse = null;
  });

  it("is the only way the app's entry makes its runtime", () => {
    // The app's own boot runs only in the real app, which no test starts —
    // so its source is held to the one rule the host's page is tested on.
    const entry = readFileSync(join(__dirname, "..", "main.tsx"), "utf8");
    expect(entry).toContain("makeRuntimeOnRoles(() => createAppRuntime())");
    expect(entry.match(/createAppRuntime\(/g)).toHaveLength(1);
  });
});
