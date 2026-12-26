import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { sdkSection } from "./resourceTestSupport.test-support";

const ROLE = "<keepdeck_role>\nReview changes.\n</keepdeck_role>";

/** Resource JS, loaded fresh for each test: the pane's session it shares is
 * one object per process. */
let startRole: typeof import("../resources/keepdeck-plugin/role-prompt.js").startRole;

describe("the role on opencode 1.x", () => {
  beforeEach(async () => {
    vi.resetModules();
    ({ startRole } = await import("../resources/keepdeck-plugin/role-prompt.js"));
  });
  afterEach(() => vi.unstubAllEnvs());

  const client = {
    session: sdkSection({
      get: async ({ path }: { path: { id: string } }) => ({
        data: { id: path.id, parentID: path.id === "ses_child" ? "ses_a" : undefined },
      }),
    }),
  };

  it("goes with every request of every main conversation, and never with a subagent's or a nameless one", async () => {
    vi.stubEnv("OPENCODE_KEEPDECK_ROLE", ROLE);
    const transform = startRole({ client })["experimental.chat.system.transform"];
    const system = async (sessionID?: string) => {
      const output = { system: ["opencode's own"] };
      await transform?.({ sessionID }, output);
      return output.system;
    };
    // The second conversation is the one after `/new`.
    for (const id of ["ses_a", "ses_a", "ses_b", "ses_a"]) {
      expect(await system(id)).toEqual(["opencode's own", ROLE]);
    }
    expect(await system("ses_child")).toEqual(["opencode's own"]);
    expect(await system()).toEqual(["opencode's own"]);
  });

  it("waits for opencode to confirm the conversation, and asks again on the next request", async () => {
    vi.stubEnv("OPENCODE_KEEPDECK_ROLE", ROLE);
    const get = vi.fn(async (): Promise<unknown> => ({ data: { id: "ses_a" } })).mockResolvedValueOnce({ error: {} });
    const transform = startRole({ client: { session: sdkSection({ get }) } })["experimental.chat.system.transform"];
    const requests = [];
    for (let n = 0; n < 3; n++) {
      const output = { system: ["opencode's own"] };
      await transform?.({ sessionID: "ses_a" }, output);
      requests.push(output.system.length);
    }
    expect(requests).toEqual([1, 2, 2]);
    expect(get).toHaveBeenCalledTimes(2);
  });

  it("holds no request for a lookup that hangs, and uses its answer once it comes", async () => {
    vi.useFakeTimers();
    try {
      vi.stubEnv("OPENCODE_KEEPDECK_ROLE", ROLE);
      let answer = (_: unknown) => {};
      const get = () => new Promise((resolve) => { answer = resolve; });
      const transform = startRole({ client: { session: sdkSection({ get }) } })["experimental.chat.system.transform"];
      const first = { system: ["opencode's own"] };
      const request = transform?.({ sessionID: "ses_a" }, first);
      await vi.advanceTimersByTimeAsync(1000);
      await request;
      expect(first.system).toEqual(["opencode's own"]);
      answer({ data: { id: "ses_a" } });
      const next = { system: ["opencode's own"] };
      await transform?.({ sessionID: "ses_a" }, next);
      expect(next.system).toEqual(["opencode's own", ROLE]);
    } finally {
      vi.useRealTimers();
    }
  });

  it("leaves the role to no opencode started from this one, and keeps it for a second start", () => {
    vi.stubEnv("OPENCODE_KEEPDECK_ROLE", ROLE);
    startRole({ client });
    expect(process.env.OPENCODE_KEEPDECK_ROLE).toBeUndefined();
    expect(startRole({ client })).toHaveProperty(["experimental.chat.system.transform"]);
  });

  it("touches no request of a pane without a role", () => {
    vi.stubEnv("OPENCODE_KEEPDECK_ROLE", "");
    expect(startRole({ client })).toEqual({});
  });
});
