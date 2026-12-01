import { describe, expect, it } from "vitest";
import { createEnablePolicy, type EnableTransition } from "./enablePolicy";

/** A backend whose calls answer when the test says, in order. */
function backend() {
  const calls: { kind: "enable" | "disable"; settle: (ok: boolean) => void }[] = [];
  const call = (kind: "enable" | "disable") =>
    new Promise<void>((resolve, reject) => {
      calls.push({ kind, settle: (ok) => (ok ? resolve() : reject(new Error("refused"))) });
    });
  return { calls, transport: { enable: () => call("enable"), disable: () => call("disable") } };
}

const flush = () => new Promise<void>((resolve) => setTimeout(resolve, 0));

describe("createEnablePolicy — pending", () => {
  it("is pending while a call is queued or under way, and read in a report says whether one is behind it", async () => {
    let desired: boolean | null = null;
    const listeners = new Set<() => void>();
    const { calls, transport } = backend();
    const heard: { transition: EnableTransition; pending: boolean }[] = [];
    const policy = createEnablePolicy(
      { desired: () => desired, subscribe: (l) => (listeners.add(l), () => listeners.delete(l)) },
      transport,
      (transition) => heard.push({ transition, pending: policy.pending() }),
      { target: "web:tasks", feature: "tasks" },
    );
    const set = (value: boolean) => {
      desired = value;
      for (const l of [...listeners]) l();
    };
    expect(policy.pending()).toBe(false);
    set(true);
    expect(policy.pending()).toBe(true);
    // Off and On again, behind the first call.
    set(false);
    set(true);
    await flush();
    calls[0]?.settle(true);
    await flush();
    calls[1]?.settle(true);
    await flush();
    expect(policy.pending()).toBe(true);
    calls[2]?.settle(false);
    await flush();
    expect(heard.map(({ transition, pending }) => [transition.desired, transition.ok, pending])).toEqual([
      [true, true, true],
      [false, true, true],
      [true, false, false],
    ]);
    expect(policy.pending()).toBe(false);
    policy.dispose();
  });
});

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
