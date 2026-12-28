import { describe, expect, it, vi } from "vitest";
import { tokenize, warm } from "./engine";

/** A core that fails to come up once, then works: the WASM or a grammar
 * failing to load is the real-world shape. */
const create = vi.hoisted(() => vi.fn<() => Promise<unknown>>());
vi.mock("@shikijs/core", () => ({ createHighlighterCore: create }));

describe("the engine's instance", () => {
  it("declines deeply nested JSON before starting Shiki", async () => {
    for (const lang of ["json", "jsonc"]) {
      expect(await tokenize("[".repeat(500) + "0" + ",0]".repeat(500), lang)).toBeNull();
    }
    expect(create).not.toHaveBeenCalled();
  });

  it("leaves WASM cold for worker startup and Lezer languages, including aliases", async () => {
    await warm(null);
    for (const lang of ["ts", "cts", "mts", "typescript", "tsx", "rs", "rust"]) {
      await warm(lang);
      expect(await tokenize("let x = 1;", lang)).not.toBeNull();
    }
    expect(create).not.toHaveBeenCalled();
  });

  it("is created again after a failed creation, not failed for good", async () => {
    create
      .mockRejectedValueOnce(new Error("wasm failed to load"))
      .mockResolvedValueOnce({
        getLanguage: () => ({}),
        codeToTokens: () => ({ tokens: [[{ content: "x", offset: 0 }]] }),
      });
    await expect(tokenize("x", "javascript")).rejects.toThrow("wasm failed to load");
    await expect(tokenize("x", "javascript")).resolves.not.toBeNull();
    expect(create).toHaveBeenCalledTimes(2);
  });
});
