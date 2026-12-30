import { describe, expect, it, vi } from "vitest";
import type { Cmd } from "../../ipc/generated/lifecycle/Cmd";
import type { CommandId } from "../../ipc/generated/lifecycle/CommandId";
import type { Outcome } from "../../ipc/generated/lifecycle/Outcome";
import type { StartTarget } from "../../ipc/generated/lifecycle/StartTarget";
import type { AskedPlan } from "../spawnSpecs";
import { createStartSteps, type StartStepPorts } from "./startSteps";

const TARGET: StartTarget = { workspace: "ws-a", instance: "ws-a#1", pane: "pane-1", run: 4, input: 2 };
const SOURCE = { agent: "claude", session: "s-1" };
const PLAN: CommandId = { op: 4, index: 1 };
const OPEN: CommandId = { op: 4, index: 3 };

function rig() {
  let seq = 7;
  let names = true;
  const ports = {
    facts: { localCwd: vi.fn((): string | null => "/landing"), seq: () => seq, names: vi.fn(() => names), sizeEpoch: vi.fn((): number | null => 3) },
    due: vi.fn(() => true),
    permitOf: vi.fn((): number | null => 11),
    probe: vi.fn(() => Promise.resolve({ exists: true })),
    build: vi.fn((_args: Parameters<StartStepPorts["build"]>[0]): ReturnType<StartStepPorts["build"]> => Promise.resolve("ready")),
    planOf: vi.fn((): AskedPlan | null => ({ command: PLAN, cwd: "/wt/kd-app-1" })),
    deliverContinuation: vi.fn<StartStepPorts["deliverContinuation"]>(async () => {}),
    claimed: vi.fn(() => Promise.resolve()),
    measure: vi.fn((): ReturnType<StartStepPorts["measure"]> => Promise.resolve({ kind: "answered", size: { kind: "ready", grid: { cols: 120, rows: 40 } } })),
    slotFree: vi.fn(() => true),
    launch: vi.fn((_args: Parameters<StartStepPorts["launch"]>[0]): { postbackMark: number } | null => ({ postbackMark: 2 })),
    opened: vi.fn((): CommandId | null => OPEN),
    postbacks: vi.fn(() => 5),
    registry: vi.fn((): ReturnType<StartStepPorts["registry"]> => Promise.resolve("absent")),
  } satisfies StartStepPorts;
  const steps = createStartSteps(ports);
  const carry = (cmd: Cmd, id: CommandId = { op: 4, index: 1 }): Promise<Outcome> | null => steps.carry({ id, owner: "runState", cmd });
  return {
    ports,
    steps,
    carry,
    move: () => {
      names = false;
      seq += 1;
    },
  };
}

const probe: Cmd = { kind: "probeDir", target: TARGET, dir: "/wt/kd-app-1" };
const fresh: Cmd = { kind: "preparePlan", target: TARGET, mode: { kind: "fresh" }, cwd: "/wt/kd-app-1" };
const before: Cmd = { kind: "measure", target: TARGET, plan: PLAN, pass: { kind: "before" }, epoch: 3 };
const after: Cmd = { kind: "measure", target: TARGET, plan: PLAN, pass: { kind: "after", permit: 11 }, epoch: 3 };
const open: Cmd = { kind: "openPane", target: TARGET, plan: PLAN, mode: { kind: "fresh" }, permit: 11, owner: { kind: "pane", pane: "pane-1" }, dir: "/wt/kd-app-1", cols: 120, rows: 40, epoch: 3 };
const read: Cmd = { kind: "readRegistry", target: TARGET, open: OPEN, source: SOURCE };

const stale = (seq: number): Outcome => ({ kind: "start", result: { kind: "stale", seq } });

describe("the start steps, as the machine commands them", () => {
  it("carries no step for a target the facts moved past, or a command the machine took back: stale, as of the newest facts", async () => {
    const { ports, carry, move } = rig();
    vi.mocked(ports.due).mockReturnValueOnce(false);
    expect(await carry(probe)).toEqual(stale(7));
    move();
    for (const cmd of [probe, fresh, before, read]) expect(await carry(cmd)).toEqual(stale(8));
    expect(ports.probe).not.toHaveBeenCalled();
    expect(ports.build).not.toHaveBeenCalled();
    expect(ports.measure).not.toHaveBeenCalled();
    expect(ports.registry).not.toHaveBeenCalled();
    expect(carry({ kind: "retire", workspace: "ws-a", pane: "pane-1" })).toBeNull();
  });

  it("checks the target again after each wait: what moved while it waited is answered stale", async () => {
    for (const cmd of [probe, fresh, before, after, read]) {
      const { ports, carry, move } = rig();
      let land = () => {};
      const held = new Promise<void>((resolve) => (land = resolve));
      vi.mocked(ports.probe).mockImplementation(() => held.then(() => ({ exists: true })));
      vi.mocked(ports.build).mockImplementation(() => held.then(() => "ready" as const));
      vi.mocked(ports.measure).mockImplementation(() => held.then(() => ({ kind: "answered" as const, size: { kind: "ready" as const, grid: { cols: 120, rows: 40 } } })));
      vi.mocked(ports.registry).mockImplementation(() => held.then(() => "absent" as const));
      const carried = carry(cmd);
      move();
      land();
      expect(await carried, cmd.kind).toEqual(stale(8));
    }
  });

  it("probes the folder a pane wakes in", async () => {
    const { ports, carry } = rig();
    expect(await carry(probe)).toEqual({ kind: "start", result: { kind: "probed", result: "present" } });
    expect(ports.probe).toHaveBeenCalledWith("/wt/kd-app-1");
    vi.mocked(ports.probe).mockResolvedValueOnce({ exists: false });
    expect(await carry(probe)).toEqual({ kind: "start", result: { kind: "probed", result: "missing" } });
    vi.mocked(ports.probe).mockRejectedValueOnce(new Error("no answer"));
    expect(await carry(probe)).toEqual({ kind: "start", result: { kind: "probed", result: "fault" } });
  });

  it("hands on the model each command names, and none for a conversation carried on", async () => {
    const { ports, carry } = rig();
    const planned = { id: "planned", effort: "high" };
    const opening = { id: "opening" };
    await carry({ ...fresh, mode: { kind: "fresh", choice: planned } });
    await carry({ ...open, mode: { kind: "fresh", choice: opening } });
    expect(ports.build).toHaveBeenLastCalledWith(expect.objectContaining({ choice: planned }));
    expect(ports.launch).toHaveBeenLastCalledWith(expect.objectContaining({ choice: opening }));
    const mode = { kind: "resume" as const, source: SOURCE, origin: "manual" as const, retry: false };
    await carry({ ...fresh, mode });
    await carry({ ...open, mode });
    expect(ports.build).toHaveBeenLastCalledWith(expect.objectContaining({ choice: null }));
    expect(ports.launch).toHaveBeenLastCalledWith(expect.objectContaining({ choice: null }));
  });

  it("builds a plan fresh or resuming, ready under its own command, and says why none was made", async () => {
    const { ports, carry } = rig();
    expect(await carry(fresh, { op: 9, index: 0 })).toEqual({ kind: "start", result: { kind: "prepared", result: { kind: "ready", plan: { op: 9, index: 0 } } } });
    expect(ports.build).toHaveBeenCalledWith({ workspace: "ws-a", pane: "pane-1", run: 4, cwd: "/wt/kd-app-1", resume: null, choice: null, plan: { op: 9, index: 0 }, stands: expect.any(Function) });
    const resume: Cmd = { ...fresh, mode: { kind: "resume", source: SOURCE, origin: "restore", retry: true } };
    await carry(resume);
    expect(ports.build).toHaveBeenLastCalledWith(expect.objectContaining({ resume: { source: SOURCE, origin: "restore", retry: true } }));
    for (const [built, result] of [
      ["unavailable", { kind: "unavailable" }],
      ["unsupported", { kind: "unsupported" }],
      [{ failed: "the plugin cannot plan it" }, { kind: "failed" }],
      [{ failed: null }, { kind: "failed" }],
    ] as const) {
      vi.mocked(ports.build).mockResolvedValueOnce(built);
      expect(await carry(fresh)).toEqual({ kind: "start", result: { kind: "prepared", result } });
    }
    vi.mocked(ports.build).mockResolvedValueOnce("superseded");
    expect(await carry(fresh)).toEqual(stale(7));
    // A fork's plan is the fork step's: nothing here was asked to build it.
    expect(await carry({ ...fresh, mode: { kind: "fork" } })).toEqual({ kind: "rejected", why: { kind: "notAsked" } });
  });

  it("lets a plan be installed only while its command stands and its target is the pane's", async () => {
    const { ports, carry, move } = rig();
    await carry(fresh, PLAN);
    const { stands } = ports.build.mock.calls[0][0];
    expect(stands()).toBe(true);
    vi.mocked(ports.due).mockReturnValueOnce(false);
    expect(stands()).toBe(false);
    move();
    expect(stands()).toBe(false);
  });

  it("delivers a prepared plan only at the first local measure, under that command", async () => {
    const { ports, carry } = rig();
    const id = { op: 19, index: 0 };
    await carry(before, id);
    expect(ports.deliverContinuation).toHaveBeenCalledWith("pane-1", PLAN, id, expect.any(Function), expect.any(Function));
    expect(ports.facts.localCwd).not.toHaveBeenCalled();
    const landing = ports.deliverContinuation.mock.calls[0][3];
    expect(landing()).toBe("/landing");
    await carry(after);
    expect(ports.deliverContinuation).toHaveBeenCalledOnce();
    ports.facts.localCwd.mockReturnValue(null);
    expect(landing()).toBeNull();
  });

  it("measures a first size for the epoch asked, one known before the permit once this page life's terminals are claimed", async () => {
    const { ports, carry } = rig();
    ports.facts.sizeEpoch.mockReturnValue(5);
    expect(await carry({ ...before, epoch: 5 })).toEqual({ kind: "start", result: { kind: "measured", result: { kind: "grid", cols: 120, rows: 40, epoch: 5 } } });
    expect(ports.claimed).toHaveBeenCalledTimes(1);
    ports.facts.sizeEpoch.mockReturnValue(3);
    vi.mocked(ports.measure).mockResolvedValueOnce({ kind: "answered", size: { kind: "notYet", missing: { kind: "cell" } } });
    expect(await carry(before)).toEqual({ kind: "start", result: { kind: "measured", result: { kind: "notYet", missing: "cell", epoch: 3 } } });
    vi.mocked(ports.measure).mockResolvedValueOnce({ kind: "fault", fault: { kind: "unreachable" } });
    expect(await carry(before)).toEqual({ kind: "start", result: { kind: "measured", result: { kind: "fault", code: "ask", epoch: 3 } } });
    expect(ports.claimed).toHaveBeenCalledTimes(1);
    vi.mocked(ports.claimed).mockRejectedValueOnce(new Error("no claim"));
    expect(await carry(before)).toEqual({ kind: "start", result: { kind: "measured", result: { kind: "fault", code: "claimed", epoch: 3 } } });
    expect(await carry(after)).toEqual({ kind: "start", result: { kind: "measured", result: { kind: "grid", cols: 120, rows: 40, epoch: 3 } } });
    expect(ports.claimed).toHaveBeenCalledTimes(2);
  });

  it("measures only while the pane's size is measured from what the epoch asked names: before the ask, after it, and after the claim", async () => {
    const { ports, carry } = rig();
    expect(await carry({ ...before, epoch: 2 })).toEqual(stale(7));
    expect(ports.measure).not.toHaveBeenCalled();
    ports.measure.mockImplementationOnce(() => {
      ports.facts.sizeEpoch.mockReturnValue(4);
      return Promise.resolve({ kind: "answered", size: { kind: "ready", grid: { cols: 120, rows: 40 } } });
    });
    expect(await carry(after)).toEqual(stale(7));
    ports.facts.sizeEpoch.mockReturnValue(3);
    ports.claimed.mockImplementationOnce(() => {
      ports.facts.sizeEpoch.mockReturnValue(4);
      return Promise.resolve();
    });
    expect(await carry(before)).toEqual(stale(7));
    ports.facts.sizeEpoch.mockReturnValue(3);
    ports.claimed.mockImplementationOnce(async () => {
      ports.planOf.mockReturnValue({ command: OPEN, cwd: "/tmp" });
    });
    expect(await carry(before)).toEqual(stale(7));
  });

  it("hands a launch over only while its size, permit, plan and slot are the ones it was decided for", async () => {
    const checks: [string, (ports: ReturnType<typeof rig>["ports"]) => void][] = [
      ["the size moved", (ports) => ports.facts.sizeEpoch.mockReturnValue(4)],
      ["the permit is not the machine's any more", (ports) => ports.permitOf.mockReturnValue(null)],
      ["the plan is another's", (ports) => ports.planOf.mockReturnValue({ command: { op: 8, index: 0 }, cwd: "/wt/kd-app-1" })],
      ["no plan is the pane's", (ports) => ports.planOf.mockReturnValue(null)],
      ["the slot is taken", (ports) => ports.slotFree.mockReturnValue(false)],
      ["the target moved", (ports) => ports.facts.names.mockReturnValue(false)],
    ];
    for (const [why, breaks] of checks) {
      const { ports, carry } = rig();
      breaks(ports);
      expect(await carry(open, OPEN), why).toEqual(stale(7));
      expect(ports.launch, why).not.toHaveBeenCalled();
    }
    const { ports, carry } = rig();
    expect(await carry({ ...open, afterTerminal: 42 }, OPEN)).toEqual({ kind: "start", result: { kind: "handedOff", open: OPEN } });
    expect(ports.launch).toHaveBeenCalledWith({
      afterTerminal: 42,
      choice: null,
      workspace: "ws-a",
      pane: "pane-1",
      cwd: "/wt/kd-app-1",
      cols: 120,
      rows: 40,
      permit: 11,
      owner: { kind: "pane", pane: "pane-1" },
      open: OPEN,
      origin: null,
    });
  });

  it("opens a pane by the plan the machine asked for, whichever command built it, in the folder its permit is for", async () => {
    // A continued pane's plan is built by its resume or its fork, never by a
    // plan step of its start — where the conversation was recorded, which
    // the team it lands on need not share.
    const { ports, carry } = rig();
    ports.planOf.mockReturnValue({ command: PLAN, cwd: "/repo/recorded" });
    expect(await carry(open, OPEN)).toEqual({ kind: "start", result: { kind: "handedOff", open: OPEN } });
    expect(ports.build).not.toHaveBeenCalled();
    expect(ports.launch).toHaveBeenCalledWith(expect.objectContaining({ cwd: "/wt/kd-app-1", permit: 11 }));
  });

  it("opens a remote pane, whose permit names no folder, where its plan was built for", async () => {
    const { ports, carry } = rig();
    ports.planOf.mockReturnValue({ command: PLAN, cwd: "/srv/remote" });
    const remote: Cmd = { ...open, owner: { kind: "remote", pane: "pane-1" }, dir: null };
    expect(await carry(remote, OPEN)).toEqual({ kind: "start", result: { kind: "handedOff", open: OPEN } });
    expect(ports.launch).toHaveBeenCalledWith(expect.objectContaining({ cwd: "/srv/remote", owner: { kind: "remote", pane: "pane-1" } }));
  });

  it("marks a resumed launch with whose resume it is now, and is stale when nothing was there to open", async () => {
    const { ports, steps, carry } = rig();
    await carry(fresh, PLAN);
    const resumed: Cmd = { kind: "openPane", target: TARGET, plan: PLAN, mode: { kind: "resume", source: SOURCE, origin: "manual", retry: false }, permit: 11, owner: { kind: "pane", pane: "pane-1" }, dir: "/wt/kd-app-1", cols: 120, rows: 40, epoch: 3 };
    vi.mocked(ports.launch).mockReturnValueOnce(null);
    expect(await carry(resumed, OPEN)).toEqual(stale(7));
    expect(ports.launch).toHaveBeenLastCalledWith(expect.objectContaining({ origin: "manual" }));
    expect(steps.exitReport("pane-1", 1)).toBeNull();
  });

  it("reports a launch's end under what the machine opened it as while its slot still holds it — told again, the same — and never once the slot held another", async () => {
    const { ports, steps, carry } = rig();
    expect(steps.exitReport("pane-1", 1)).toBeNull();
    await carry(open, OPEN);
    vi.mocked(ports.opened).mockReturnValueOnce({ op: 12, index: 0 });
    expect(steps.exitReport("pane-1", 0)).toBeNull();
    expect(steps.exitReport("pane-1", 0)).toBeNull();
    await carry(open, OPEN);
    const report = { workspace: "ws-a", pane: "pane-1", run: 4, open: OPEN, code: null, postbackMark: 2, postbacks: 5 };
    expect(steps.exitReport("pane-1", null)).toEqual(report);
    // Told again once a word came in and with another code: as it first
    // ended.
    vi.mocked(ports.postbacks).mockReturnValue(6);
    expect(steps.exitReport("pane-1", 1)).toEqual(report);
  });

  it("forgets a launch whose slot holds another once the next launch is handed over", async () => {
    const { ports, steps, carry } = rig();
    await carry(open, OPEN);
    vi.mocked(ports.opened).mockReturnValueOnce({ op: 12, index: 0 });
    const other: Cmd = { ...open, target: { ...TARGET, pane: "pane-2" }, owner: { kind: "pane", pane: "pane-2" } };
    await carry(other, { op: 5, index: 2 });
    expect(steps.exitReport("pane-1", 0)).toBeNull();
  });

  it("reads the registry of the conversation a launch ended with", async () => {
    const { ports, carry } = rig();
    for (const [said, result] of [
      ["live", "live"],
      ["absent", "free"],
      ["unknown", "unknown"],
      [null, "noRegistry"],
    ] as const) {
      vi.mocked(ports.registry).mockResolvedValueOnce(said);
      expect(await carry(read)).toEqual({ kind: "start", result: { kind: "registry", result } });
    }
    expect(ports.registry).toHaveBeenCalledWith(SOURCE);
    vi.mocked(ports.registry).mockRejectedValueOnce(new Error("no answer"));
    expect(await carry(read)).toEqual({ kind: "start", result: { kind: "registry", result: "unknown" } });
  });
});
