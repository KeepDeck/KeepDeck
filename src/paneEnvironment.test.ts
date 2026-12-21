import { afterEach, describe, expect, it, vi } from "vitest";

describe("the unit tests' environment", () => {
  afterEach(() => {
    vi.unstubAllEnvs();
  });

  it("drops what a KeepDeck pane hands its shell and keeps the runner's opt-ins for live programs", async () => {
    for (const name of ["KEEPDECK_BRIDGE", "OPENCODE_KEEPDECK_CHANNEL", "KEEPDECK_HOST_BINARY", "KEEPDECK_TEST_CODEX", "OPENCODE_CONFIG_CONTENT"]) {
      vi.stubEnv(name, "set");
    }
    vi.resetModules();
    await import("./paneEnvironment.test-support");
    expect(process.env.KEEPDECK_BRIDGE).toBeUndefined();
    expect(process.env.OPENCODE_KEEPDECK_CHANNEL).toBeUndefined();
    expect(process.env.KEEPDECK_HOST_BINARY).toBeUndefined();
    expect(process.env.KEEPDECK_TEST_CODEX).toBe("set");
    expect(process.env.OPENCODE_CONFIG_CONTENT).toBe("set");
  });
});
