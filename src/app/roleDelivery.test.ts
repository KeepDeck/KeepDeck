import { beforeEach, describe, expect, it, vi } from "vitest";
import { shipped } from "../ipc/generated/roles/catalogExamples";
import { rolesSession } from "../ipc/roleSession";
import { roleFormsOf } from "../presentation/roleInstructions";
import { getRoleCatalog } from "./roleCatalogManager";
import { createRoleDelivery } from "./roleDelivery";

vi.mock("../ipc/roleSession", () => ({ rolesSession: vi.fn() }));
vi.mock("./roleCatalogManager", () => ({ getRoleCatalog: vi.fn() }));
vi.mock("./spawnSpecs", () => ({ peekPaneSpawnSpec: () => ({ roleCoverage: "process" }) }));

const seat = { address: "reviewer-1", roleId: null };
const context = { conversation: "abc", compacted: false };

describe("a role carried by a hook", () => {
  beforeEach(() => {
    vi.mocked(getRoleCatalog).mockReturnValue(shipped);
    vi.mocked(rolesSession).mockReset().mockImplementation(async (_, __, ___, event) =>
      event.kind === "observe" && event.canDeliver ? { number: 12, form: "core" } : null,
    );
  });

  it("orders the binding and live readings, then renders the latest core and grants at handover", async () => {
    const lane = createRoleDelivery(() => seat, () => true);
    lane.bound({ paneId: "p", terminalId: 7, sessionId: "abc" });
    lane.measured("p", 7, "abc", 53000);
    const pending = lane.offer("p", 7, context);
    const edited: typeof shipped = {
      ...shipped,
      roles: shipped.roles.map((role) => role.id === "reviewer"
        ? { ...role, charter: ["New core.", "New details."], coreLines: 1 }
        : role),
      sections: { ...shipped.sections, reviewer: [...shipped.sections.reviewer, { kind: "manageBoard" }] },
    };
    vi.mocked(getRoleCatalog).mockReturnValue(edited);
    const offer = await pending;
    expect(offer?.text).toBe(roleFormsOf(edited, "reviewer").reminder);
    expect(offer?.text).toContain("New core.");
    expect(offer?.text).not.toContain("New details.");
    await offer?.replied(true);
    expect(vi.mocked(rolesSession).mock.calls).toEqual([
      ["p", 7, "process", { kind: "bound", conversation: "abc" }],
      ["p", 7, "process", { kind: "observe", ...context, tokens: 53000, canDeliver: false }],
      ["p", 7, "process", { kind: "observe", ...context, tokens: null, canDeliver: true }],
      ["p", 7, "process", { kind: "replied", number: 12, delivered: true }],
    ]);
  });

  it("retries a lost acknowledgement with exactly the original number", async () => {
    const lane = createRoleDelivery(() => seat, () => true);
    const offer = await lane.offer("p", 7, context);
    vi.mocked(rolesSession).mockRejectedValueOnce(new Error("lost"));
    await offer?.replied(false);
    const calls = vi.mocked(rolesSession).mock.calls;
    expect(calls).toHaveLength(3);
    expect(calls[1]).toEqual(["p", 7, "process", { kind: "replied", number: 12, delivered: false }]);
    expect(calls[2]).toEqual(calls[1]);
  });

  it("leaves a remote client on the standing briefing path", async () => {
    const lane = createRoleDelivery(() => seat, () => false);
    lane.bound({ paneId: "p", terminalId: 7, sessionId: "abc" });
    lane.measured("p", 7, "abc", 53000);
    lane.compacted("p", 7, "abc");
    expect(await lane.offer("p", 7, context)).toBeNull();
    expect(rolesSession).not.toHaveBeenCalled();
  });

  it("notes a compaction the store recorded before the next hook asks, claiming nothing for it", async () => {
    const lane = createRoleDelivery(() => seat, () => true);
    lane.compacted("p", 7, "abc");
    await lane.offer("p", 7, context);
    expect(vi.mocked(rolesSession).mock.calls.map(([, , , event]) => event)).toEqual([
      { kind: "observe", conversation: "abc", compacted: true, tokens: null, canDeliver: false },
      { kind: "observe", ...context, tokens: null, canDeliver: true },
    ]);
  });

  it("releases the pending delivery when the pane is gone", async () => {
    const lane = createRoleDelivery(() => null, () => true);
    expect(await lane.offer("p", 7, context)).toBeNull();
    expect(rolesSession).toHaveBeenLastCalledWith("p", 7, "process", { kind: "replied", number: 12, delivered: false });
  });

  it("does not claim a delivery on an old binding or a refused request", async () => {
    const lane = createRoleDelivery(() => seat, () => true);
    lane.bound({ paneId: "p", sessionId: "abc" });
    vi.mocked(rolesSession).mockRejectedValueOnce(new Error("gone"));
    expect(await lane.offer("p", 7, context)).toBeNull();
    expect(rolesSession).toHaveBeenCalledTimes(1);
  });
});
