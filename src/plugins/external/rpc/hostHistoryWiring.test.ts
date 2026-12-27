import { describe, expect, it } from "vitest";
import { agentEntry, dispatchHarness } from "./hostDispatch.testSupport";
import { present } from "@keepdeck/plugin-api/testing";

describe("history pages from external agents", () => {
  const page = { offset: 0, limit: 10 };

  it("the shortfall survives the crossing — the boundary rebuilds it, not drops it", async () => {
    const h = dispatchHarness();
    await h.dispatch.call("agents.register", [
      1,
      { ...agentEntry, hasHistory: true },
    ]);
    const history = present(h.agent().history, "the agent's history");
    const asked = history.transcriptPage("/store/s-1", page);
    await h.settleHistory(0, {
      entries: [],
      shortfall: [
        { kind: "turns", total: 900, returned: 0 },
        { kind: "parts", unreadableParts: 2 },
      ],
      forkedAt: "a field the boundary must drop",
    });
    await expect(asked).resolves.toEqual({
      entries: [],
      shortfall: [
        { kind: "turns", total: 900, returned: 0 },
        { kind: "parts", unreadableParts: 2 },
      ],
    });
  });

  it("rejects a bare array in place of a page", async () => {
    const h = dispatchHarness();
    await h.dispatch.call("agents.register", [1, { ...agentEntry, hasHistory: true }]);
    const history = present(h.agent().history, "the agent's history");
    const asPage = history.transcriptPage("/store/s-1", page);
    await h.settleHistory(0, [{ role: "user", text: "hi" }]);
    await expect(asPage).rejects.toThrow("malformed");
  });
});
