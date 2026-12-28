import { packThemed } from "./packed";
import { afterEach, describe, expect, it, vi } from "vitest";
import { serve } from "./serve";
import type { HighlightReply } from "./protocol";

/** serve's subject is the protocol — which request reaches the engine, and
 * what goes back under which id — so the engine is a stand-in here. What a
 * real grammar makes of a text is engine.test's. */
const engine = vi.hoisted(() => ({
  tokenize: vi.fn<(text: string, lang: string) => Promise<unknown>>(),
  warm: vi.fn<(lang: string | null) => Promise<void>>(),
}));
vi.mock("./engine", () => engine);

/** One request served, its reply awaited. */
function ask(data: unknown): Promise<HighlightReply> {
  return new Promise((resolve) => serve(data, resolve));
}

afterEach(() => {
  vi.clearAllMocks();
  vi.restoreAllMocks();
});

describe("serve", () => {
  it("answers a tokenize under its own id with what the engine made of it", async () => {
    const lines = packThemed("const", [[{ content: "const", color: "#c678dd" }]]);
    engine.tokenize.mockResolvedValueOnce(lines).mockResolvedValueOnce(null);

    expect(await ask({ kind: "tokenize", id: 7, text: "const", lang: "typescript" })).toEqual({ id: 7, lines });
    expect(engine.tokenize).toHaveBeenLastCalledWith("const", "typescript");
    // A language the kit didn't load: the engine's null, passed on as is.
    expect(await ask({ kind: "tokenize", id: 8, text: "x", lang: "brainfuck" })).toEqual({ id: 8, lines: null });
  });

  it("answers a failed tokenize with the failure, under its id", async () => {
    engine.tokenize.mockRejectedValueOnce(new Error("wasm failed to load"));
    expect(await ask({ kind: "tokenize", id: 9, text: "x", lang: "typescript" })).toEqual({
      id: 9,
      error: "wasm failed to load",
    });
  });

  it("acknowledges failed and successful warm-ups so the queue can advance", async () => {
    engine.warm.mockRejectedValueOnce(new Error("no wasm")).mockResolvedValueOnce(undefined);
    expect(await ask({ kind: "warm", id: 1, lang: "rust" })).toEqual({ id: 1, error: "no wasm" });
    expect(await ask({ kind: "warm", id: 2, lang: null })).toEqual({ id: 2, lines: null });
    expect(engine.tokenize).not.toHaveBeenCalled();
  });
});
