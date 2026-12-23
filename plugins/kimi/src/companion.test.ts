import { readdirSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { COMPANION_DESCRIPTORS, parentDirectory } from "./companion";

describe("Kimi companions", () => {
  it("sets up every companion this build ships", () => {
    // One left out of the list ships and is never installed.
    const shipped = readdirSync(new URL("../resources", import.meta.url), { withFileTypes: true })
      .filter((entry) => entry.isDirectory())
      .map((entry) => entry.name);
    expect(COMPANION_DESCRIPTORS.map((companion) => companion.resourceDirectoryName).sort()).toEqual(shipped.sort());
  });
});

describe("Kimi companion resource paths", () => {
  it("derives the installable folder on POSIX and Windows", () => {
    expect(parentDirectory("/App/resources/reporter/kimi.plugin.json")).toBe(
      "/App/resources/reporter",
    );
    expect(parentDirectory("C:\\App\\reporter\\kimi.plugin.json")).toBe(
      "C:\\App\\reporter",
    );
  });

  it("rejects a bare filename", () => {
    expect(parentDirectory("kimi.plugin.json")).toBeNull();
  });
});
