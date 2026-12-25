import { describe, expect, it } from "vitest";
import { createEnablePolicy, type EnableTransition } from "./enablePolicy";

const flush = () => new Promise<void>((resolve) => setTimeout(resolve, 0));

describe("createEnablePolicy — a refusal's words", () => {
  /** The report of an enable refused with `thrown`, under `options`. */
  async function refusedWith(thrown: unknown, failureDetail?: (error: unknown) => string | null): Promise<EnableTransition | undefined> {
    const heard: EnableTransition[] = [];
    const policy = createEnablePolicy(
      { desired: () => true, subscribe: () => () => {} },
      { enable: () => Promise.reject(thrown), disable: () => Promise.resolve() },
      (transition) => heard.push(transition),
      { target: "web:tasks", feature: "tasks", ...(failureDetail ? { failureDetail } : {}) },
    );
    await flush();
    policy.dispose();
    return heard[0];
  }

  it("says the feature's own words for a code it knows, else the thrown value's message", async () => {
    const coded = { kind: "held" };
    const words = (error: unknown) => (error === coded ? "owned by another copy" : null);
    expect(await refusedWith(coded, words)).toEqual({ desired: true, ok: false, detail: "owned by another copy" });
    expect((await refusedWith(new Error("transport down"), words))?.detail).toBe("transport down");
    expect((await refusedWith(new Error("transport down")))?.detail).toBe("transport down");
  });
});
