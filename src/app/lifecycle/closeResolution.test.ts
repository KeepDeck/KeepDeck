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

/** The owner over a snapshot the test moves and replies it gives by hand. */
function resolving() {
  let snapshot = { closeFailures: [failure] };
  const replies: ((reply: Reply) => void)[] = [];
  const owner = createCloseResolution({
    snapshot: { current: () => snapshot, subscribe: () => () => {} },
    send: () => new Promise((resolve) => replies.push(resolve)),
  });
  const show = (next: Partial<CloseFailure>) => {
    snapshot = { closeFailures: [{ ...failure, ...next }] };
    return owner.current()[0];
  };
  return { owner, replies, show };
}

const unwritten: Reply = { kind: "answered", answer: { kind: "refused", refusal: { kind: "journalUnavailable" } } };

describe("resolving an unfinished close", () => {
  it("holds one choice while it is written, and says why it was not", async () => {
    const { owner, replies, show } = resolving();

    const chosen = owner.resolve(failure, "retry");
    void owner.resolve(failure, "keep");
    expect(replies).toHaveLength(1);

    expect(show({ canResolve: false }).sending).toBe(true);
    expect(show({ canResolve: true }).sending).toBe(true);
    replies[0](unwritten);
    await chosen;

    expect(owner.current()[0]).toMatchObject({
      sending: false,
      refused: { kind: "refused", refusal: { kind: "journalUnavailable" } },
    });
    void owner.resolve(failure, "keep");
    expect(replies).toHaveLength(2);
  });

  it("keeps a late refusal of an earlier attempt off the one shown now", async () => {
    const { owner, replies, show } = resolving();

    const earlier = owner.resolve(failure, "retry");
    void owner.resolve(show({ attempt: 2 }).failure, "keep");
    replies[0](unwritten);
    await earlier;

    expect(owner.current()[0]).toMatchObject({ sending: true, refused: null });
  });
});
