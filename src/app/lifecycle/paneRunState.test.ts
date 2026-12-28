import { describe, expect, it, vi } from "vitest";
import type { Cmd } from "../../ipc/generated/lifecycle/Cmd";
import type { CommandId } from "../../ipc/generated/lifecycle/CommandId";
import type { Discard } from "../../ipc/generated/lifecycle/Discard";
import type { Due } from "../../ipc/generated/lifecycle/Due";
import type { Outcome } from "../../ipc/generated/lifecycle/Outcome";
import type { CommandOwner } from "../lifecycleSnapshot";
import type { Built } from "./continuationPlans";
import { createPaneRunState, type RunStatePorts } from "./paneRunState";

const SOURCE = { agent: "claude", session: "s-1" };
const DRAFT = { agentType: "claude", role: "impl-1", yolo: true };
const DISCARD: Discard = { plugin: "keepdeck.claude", onceStarted: ["/kd/spec"], ifNeverStarted: ["/c/fork.jsonl"] };
const fork: Cmd = { kind: "fork", workspace: "ws-a", pane: "pane-7", source: SOURCE, cwd: "/repo", draft: DRAFT };
const BUILT: Built<null> = { kind: "built", value: null };

function rig(build: RunStatePorts["buildFork"] = () => Promise.resolve({ kind: "built", value: DISCARD })) {
  let accept: (bound: { paneId: string }) => void = () => {};
  const ports: RunStatePorts = {
    seatOf: () => undefined,
    due: vi.fn(() => true),
    buildFork: vi.fn(build),
    buildResume: vi.fn(() => Promise.resolve(BUILT)),
    dropPlan: vi.fn(),
    letGo: vi.fn(() => Promise.resolve()),
    opened: vi.fn((): CommandId | null => null),
    slotFree: vi.fn(() => true),
    bindings: {
      subscribe(listener) {
        accept = listener;
        return () => {};
      },
    },
    hookEnded: vi.fn(),
    steps: { carry: vi.fn((due: Due): Promise<Outcome> | null => (due.cmd.kind === "probeDir" ? Promise.resolve(PROBED) : null)) },
  };
  const { runState, forkStep } = createPaneRunState(ports);
  const carry = (owner: CommandOwner, cmd: Cmd, op = 3): Promise<Outcome> => owner.carry({ id: { op, index: 0 }, owner: "runState", cmd });
  return { ports, runState, forkStep, carry, bind: (paneId: string) => accept({ paneId }) };
}

const PROBED: Outcome = { kind: "start", result: { kind: "probed", result: "present" } };

describe("the pane's run state, as the machine commands it", () => {
  it("hands a start's steps to their owner, and carries its own commands itself", async () => {
    const { ports, runState, carry } = rig();
    const probe: Cmd = { kind: "probeDir", target: { workspace: "ws-a", instance: "ws-a#1", pane: "pane-2", run: 3, input: 0 }, dir: "/repo" };
    expect(await carry(runState, probe)).toEqual(PROBED);
    expect(await carry(runState, { kind: "retire", workspace: "ws-a", pane: "pane-2" })).toEqual({ kind: "applied", revision: null });
    expect(ports.steps.carry).toHaveBeenCalledTimes(2);
    expect(ports.dropPlan).toHaveBeenCalledWith("pane-2");
  });

  it("compares the seat at retirement before revoking the running agent's reports", async () => {
    const { ports, runState, carry } = rig();
    const expectedOpen = { op: 7, index: 0 };
    const cmd: Cmd = { kind: "retireSeat", pane: "pane-1", terminal: 11, expectedOpen, activity: "ready" };
    const ready = { terminal: 11, activity: "ready" } as const;
    ports.opened = () => expectedOpen;
    for (const observed of [undefined, { ...ready, activity: "working" }, { ...ready, terminal: 12 }] as const) {
      ports.seatOf = () => observed;
      expect((await carry(runState, cmd)).kind).toBe("rejected");
    }
    ports.seatOf = () => ready;
    ports.opened = () => ({ ...expectedOpen, op: 8 });
    expect((await carry(runState, cmd)).kind).toBe("rejected");
    expect(ports.dropPlan).not.toHaveBeenCalled();
    ports.opened = () => expectedOpen;
    expect((await carry(runState, cmd)).kind).toBe("applied");
    expect(ports.dropPlan).toHaveBeenCalledExactlyOnceWith("pane-1");
  });

  it("keeps a late fork rollback until that operation retires the unbound pane", async () => {
    const undo = vi.fn(async () => {});
    const release = vi.fn(async () => {});
    let finish!: () => void;
    const { runState, forkStep, carry } = rig(async ({ preparation }) => {
      expect(preparation?.cancelled()).toBe(false);
      await new Promise<void>((resolve) => { finish = resolve; });
      expect(preparation?.cancelled()).toBe(true);
      preparation?.onFinish(release);
      preparation?.onRollback(undo);
      return { kind: "built", value: DISCARD };
    });
    const building = carry(forkStep, fork);
    await carry(runState, { kind: "dropBuild", op: 3 });
    finish();
    await building;
    const retire = { kind: "retire", workspace: "ws-a", pane: "pane-7" } as const;
    await carry(runState, retire, 4);
    expect(undo).not.toHaveBeenCalled();
    await carry(runState, retire);
    await carry(runState, retire);
    expect(undo).toHaveBeenCalledOnce();
    expect(release).toHaveBeenCalledOnce();
    expect(undo).toHaveBeenCalledBefore(release);
  });

  it("never rolls back a fork after the binding was accepted", async () => {
    const undo = vi.fn(async () => {});
    const release = vi.fn(async () => {});
    const { runState, forkStep, carry, bind } = rig(async ({ preparation }) => {
      preparation?.onFinish(release);
      preparation?.onRollback(undo);
      return { kind: "built", value: DISCARD };
    });
    await carry(forkStep, fork);
    bind("pane-7");
    expect(release).toHaveBeenCalledOnce();
    await carry(runState, { kind: "retire", workspace: "ws-a", pane: "pane-7" });
    expect(undo).not.toHaveBeenCalled();
  });

  it("calls the fork hook, hands back the scaffolding it declared, and says the call ended", async () => {
    const { ports, forkStep, carry } = rig();
    expect(await carry(forkStep, fork)).toEqual({ kind: "forked", discard: DISCARD });
    expect(ports.hookEnded).toHaveBeenCalledWith(3);
  });

  it("says the call ended when the hook failed, too", async () => {
    const { ports, forkStep, carry } = rig(() => Promise.reject(new Error("store layout changed")));
    await expect(carry(forkStep, fork)).rejects.toThrow("store layout changed");
    expect(ports.hookEnded).toHaveBeenCalledWith(3);
  });

  it("hands the build its own ask's draft, and gives the machine a build's refusal as the owner's", async () => {
    const { ports, runState, forkStep, carry } = rig(() => Promise.resolve({ kind: "refused", why: { kind: "notAsked" } }));
    expect(await carry(forkStep, fork)).toEqual({ kind: "rejected", why: { kind: "notAsked" } });
    expect(ports.buildFork).toHaveBeenCalledWith({ workspace: "ws-a", pane: "pane-7", source: SOURCE, cwd: "/repo", draft: DRAFT, plan: { op: 3, index: 0 }, stands: expect.any(Function), preparation: expect.objectContaining({ cancelled: expect.any(Function), onRollback: expect.any(Function) }) });
    expect(ports.hookEnded).toHaveBeenCalledWith(3);
    vi.mocked(ports.buildResume).mockResolvedValue({ kind: "refused", why: { kind: "unreadable", what: "agent" } });
    expect(await carry(runState, { kind: "prepareResume", workspace: "ws-a", pane: "pane-2", source: SOURCE, draft: null })).toEqual({
      kind: "rejected",
      why: { kind: "unreadable", what: "agent" },
    });
  });

  it("skips a cancelled fork and resume, and still settles the fork hook", async () => {
    const { ports, runState, forkStep, carry } = rig();
    vi.mocked(ports.due).mockReturnValue(false);
    await carry(forkStep, fork);
    await carry(runState, { kind: "prepareResume", workspace: "ws-a", pane: "pane-2", source: SOURCE, draft: DRAFT });
    expect(ports.buildFork).not.toHaveBeenCalled();
    expect(ports.hookEnded).toHaveBeenCalledWith(3);
    expect(ports.buildResume).not.toHaveBeenCalled();
  });

  it("drops a dropped attempt's plan, and still hands back what its late build made", async () => {
    let finish: (built: Built<Discard>) => void = () => {};
    const { ports, runState, forkStep, carry } = rig(() => new Promise((resolve) => (finish = resolve)));
    const forking = carry(forkStep, fork);
    expect(await carry(runState, { kind: "dropBuild", op: 3 })).toEqual({ kind: "applied", revision: null });
    expect(ports.dropPlan).toHaveBeenCalledWith("pane-7", { op: 3, index: 0 });
    finish({ kind: "built", value: DISCARD });
    // The late hook still reports the files to roll back, without another drop.
    expect(await forking).toEqual({ kind: "forked", discard: DISCARD });
    expect(ports.dropPlan).toHaveBeenCalledOnce();
    expect(ports.hookEnded).toHaveBeenCalledWith(3);
  });

  it("drops only the expired resume plan even when its build lands late", async () => {
    let finish = () => {};
    const { ports, runState, carry } = rig();
    vi.mocked(ports.buildResume).mockReturnValue(new Promise<Built<null>>((resolve) => (finish = () => resolve(BUILT))));
    const preparing = carry(runState, { kind: "prepareResume", workspace: "ws-a", pane: "pane-2", source: SOURCE, draft: DRAFT }, 5);
    await carry(runState, { kind: "dropBuild", op: 5 });
    expect(ports.dropPlan).toHaveBeenCalledWith("pane-2", { op: 5, index: 0 });
    finish();
    expect(await preparing).toEqual({ kind: "applied", revision: null });
    expect(ports.dropPlan).toHaveBeenCalledOnce();
  });

  it("answers whether a launch is bound with the binding lane's verdict, before the question or after", async () => {
    const { runState, carry, bind } = rig();
    bind("pane-1");
    expect(await carry(runState, { kind: "reportBinding", workspace: "ws-a", pane: "pane-1", op: 3 })).toEqual({ kind: "applied", revision: null });
    let answered = false;
    const asked = carry(runState, { kind: "reportBinding", workspace: "ws-a", pane: "pane-2", op: 4 }).then(() => (answered = true));
    await Promise.resolve();
    expect(answered).toBe(false);
    bind("pane-2");
    await asked;
    expect(answered).toBe(true);
  });

  it("retires a pane's plan and prepares a resumed one", async () => {
    const { ports, runState, carry } = rig();
    await carry(runState, { kind: "retire", workspace: "ws-a", pane: "pane-1" });
    expect(ports.dropPlan).toHaveBeenCalledWith("pane-1");
    await carry(runState, { kind: "prepareResume", workspace: "ws-a", pane: "pane-2", source: SOURCE, draft: DRAFT });
    expect(ports.buildResume).toHaveBeenCalledWith({ workspace: "ws-a", pane: "pane-2", source: SOURCE, draft: DRAFT, plan: { op: 3, index: 0 }, stands: expect.any(Function) });
    expect((await carry(runState, fork)).kind).toBe("rejected");
  });

  it("ends only the launch a command names: one another launch replaced is refused, an empty slot left as it is", async () => {
    const { ports, runState, carry } = rig();
    const old = { op: 4, index: 2 };
    const retire: Cmd = { kind: "retire", workspace: "ws-a", pane: "pane-1", expectedOpen: old };
    const release: Cmd = { kind: "release", workspace: "ws-a", pane: "pane-1", inPlace: true, expectedOpen: old };
    // Nothing runs there: nothing to end.
    expect(await carry(runState, retire)).toEqual({ kind: "unchanged", revision: null });
    expect(await carry(runState, release)).toEqual({ kind: "unchanged", revision: null });
    // Something runs there that is not the launch named — one the machine
    // opened since, or one it did not open: the machine gives the attempt up.
    vi.mocked(ports.slotFree).mockReturnValue(false);
    for (const now of [null, { op: 9, index: 0 }, { op: 4, index: 0 }]) {
      vi.mocked(ports.opened).mockReturnValue(now);
      expect(await carry(runState, retire)).toEqual({ kind: "rejected", why: { kind: "gone", what: "agent" } });
      expect(await carry(runState, release)).toEqual({ kind: "rejected", why: { kind: "gone", what: "agent" } });
    }
    expect(ports.dropPlan).not.toHaveBeenCalled();
    expect(ports.letGo).not.toHaveBeenCalled();
    vi.mocked(ports.opened).mockReturnValue({ ...old });
    expect(await carry(runState, retire)).toEqual({ kind: "applied", revision: null });
    expect(await carry(runState, release)).toEqual({ kind: "applied", revision: null });
    expect(ports.dropPlan).toHaveBeenCalledWith("pane-1");
    expect(ports.letGo).toHaveBeenCalledWith({ workspace: "ws-a", pane: "pane-1", replacedInPlace: true });
  });

  it("lets go of a stopped pane's process as the machine says, and answers once it has", async () => {
    // The answer waits for the letting go: the machine's operation is not
    // over until the slot a next launch would find taken is empty.
    let done = () => {};
    const { ports, runState, carry } = rig();
    vi.mocked(ports.letGo).mockReturnValue(new Promise<void>((resolve) => (done = resolve)));
    let answered = false;
    const carried = carry(runState, { kind: "release", workspace: "ws-a", pane: "pane-1", inPlace: true }).then((outcome) => {
      answered = true;
      return outcome;
    });
    await Promise.resolve();
    expect(ports.letGo).toHaveBeenCalledWith({ workspace: "ws-a", pane: "pane-1", replacedInPlace: true });
    expect(answered).toBe(false);
    done();
    expect(await carried).toEqual({ kind: "applied", revision: null });
  });
});
