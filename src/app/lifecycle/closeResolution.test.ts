import { describe, expect, it } from "vitest";
import type { CloseFailure } from "../../ipc/generated/lifecycle/CloseFailure";
import type { Intent } from "../../ipc/generated/lifecycle/Intent";
import type { Reply } from "../../ipc/generated/lifecycle/Reply";
import { createCloseResolution } from "./closeResolution";

const failure: CloseFailure = {
  workspace: "ws-1",
  name: "Project",
  op: 7,
  attempt: 1,
  canResolve: true,
  failures: [],
};

describe("resolving an unfinished close", () => {
  it("sends one choice per attempt, and again only after a refusal", async () => {
    const snapshot = { closeFailures: [failure] };
    const sent: Intent[] = [];
    const replies: ((reply: Reply) => void)[] = [];
    const owner = createCloseResolution({
      snapshot: { current: () => snapshot, subscribe: () => () => {} },
      send: (intent) => {
        sent.push(intent);
        return new Promise((resolve) => replies.push(resolve));
      },
    });

    owner.resolve(failure, "retry");
    owner.resolve(failure, "keep");
    expect(sent).toHaveLength(1);

    replies[0]({ kind: "unavailable" });
    await new Promise((resolve) => setTimeout(resolve));
    expect(owner.current()[0].sending).toBe(false);
    owner.resolve(failure, "keep");
    expect(sent).toHaveLength(2);
  });
});
