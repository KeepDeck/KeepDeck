import { describe, expect, it, vi } from "vitest";
import type { Cmd } from "../../ipc/generated/lifecycle/Cmd";
import type { CommandId } from "../../ipc/generated/lifecycle/CommandId";
import type { Outcome } from "../../ipc/generated/lifecycle/Outcome";
import type { StartTarget } from "../../ipc/generated/lifecycle/StartTarget";
import { createStartSteps, type StartStepPorts } from "./startSteps";

const TARGET: StartTarget = { workspace: "ws-a", instance: "ws-a#1", pane: "pane-1", run: 4, input: 2 };
const SOURCE = { agent: "claude", session: "s-1" };
const PLAN: CommandId = { op: 4, index: 1 };
const OPEN: CommandId = { op: 4, index: 3 };

function rig() {
  let seq = 7;
  let names = true;
  const ports = {
    facts: { seq: () => seq, names: vi.fn(() => names), sizeEpoch: vi.fn((): number | null => 3) },
    due: vi.fn(() => true),
    permitOf: vi.fn((): number | null => 11),
    probe: vi.fn(() => Promise.resolve({ exists: true })),
    build: vi.fn((): ReturnType<StartStepPorts["build"]> => Promise.resolve("ready")),
    planOf: vi.fn((): CommandId | null => PLAN),
    claimed: vi.fn(() => Promise.resolve()),
    measure: vi.fn((): ReturnType<StartStepPorts["measure"]> => Promise.resolve({ kind: "answered", size: { kind: "ready", grid: { cols: 120, rows: 40 } } })),
    slotFree: vi.fn(() => true),
    launch: vi.fn((): { postbackMark: number } | null => ({ postbackMark: 2 })),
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

  it("builds a plan fresh or resuming, ready under its own command, and says why none was made", async () => {
    const { ports, carry } = rig();
    expect(await carry(fresh, { op: 9, index: 0 })).toEqual({ kind: "start", result: { kind: "prepared", result: { kind: "ready", plan: { op: 9, index: 0 } } } });
    expect(ports.build).toHaveBeenCalledWith({ workspace: "ws-a", pane: "pane-1", cwd: "/wt/kd-app-1", resume: null, plan: { op: 9, index: 0 } });
    const resume: Cmd = { ...fresh, mode: { kind: "resume", source: SOURCE, origin: "restore", retry: true } };
    await carry(resume);
    expect(ports.build).toHaveBeenLastCalledWith(expect.objectContaining({ resume: { source: SOURCE, origin: "restore", retry: true } }));
    for (const [built, result] of [
      ["unavailable", { kind: "unavailable" }],
      ["unsupported", { kind: "unsupported" }],
      ["failed", { kind: "failed" }],
    ] as const) {
      vi.mocked(ports.build).mockResolvedValueOnce(built);
      expect(await carry(fresh)).toEqual({ kind: "start", result: { kind: "prepared", result } });
    }
    vi.mocked(ports.build).mockResolvedValueOnce("superseded");
    expect(await carry(fresh)).toEqual(stale(7));
    // A fork's plan is the fork step's: nothing here was asked to build it.
    expect(await carry({ ...fresh, mode: { kind: "fork" } })).toEqual({ kind: "rejected", why: { kind: "notAsked" } });
  });

  it("measures a first size for the epoch asked, one known before the permit once this page life's terminals are claimed", async () => {
    const { ports, carry } = rig();
    expect(await carry({ ...before, epoch: 5 })).toEqual({ kind: "start", result: { kind: "measured", result: { kind: "grid", cols: 120, rows: 40, epoch: 5 } } });
    expect(ports.claimed).toHaveBeenCalledTimes(1);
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

  it("hands a launch over only while its size, permit, plan and slot are the ones it was decided for", async () => {
    const checks: [string, (ports: ReturnType<typeof rig>["ports"]) => void][] = [
      ["the size moved", (ports) => ports.facts.sizeEpoch.mockReturnValue(4)],
      ["the permit is not the machine's any more", (ports) => ports.permitOf.mockReturnValue(null)],
      ["the plan is another's", (ports) => ports.planOf.mockReturnValue({ op: 8, index: 0 })],
      ["the slot is taken", (ports) => ports.slotFree.mockReturnValue(false)],
      ["the target moved", (ports) => ports.facts.names.mockReturnValue(false)],
    ];
    for (const [why, breaks] of checks) {
      const { ports, carry } = rig();
      await carry(fresh, PLAN);
      breaks(ports);
      expect(await carry(open, OPEN), why).toEqual(stale(7));
      expect(ports.launch, why).not.toHaveBeenCalled();
    }
    const { ports, carry } = rig();
    expect(await carry(open, OPEN)).toEqual(stale(7));
    await carry(fresh, PLAN);
    expect(await carry(open, OPEN)).toEqual({ kind: "start", result: { kind: "handedOff", open: OPEN } });
    expect(ports.launch).toHaveBeenCalledWith({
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

  it("marks a resumed launch with whose resume it is now, and is stale when nothing was there to open", async () => {
    const { ports, steps, carry } = rig();
    await carry(fresh, PLAN);
    const resumed: Cmd = { kind: "openPane", target: TARGET, plan: PLAN, mode: { kind: "resume", source: SOURCE, origin: "manual", retry: false }, permit: 11, owner: { kind: "pane", pane: "pane-1" }, dir: "/wt/kd-app-1", cols: 120, rows: 40, epoch: 3 };
    vi.mocked(ports.launch).mockReturnValueOnce(null);
    expect(await carry(resumed, OPEN)).toEqual(stale(7));
    expect(ports.launch).toHaveBeenLastCalledWith(expect.objectContaining({ origin: "manual" }));
    expect(steps.exitReport("pane-1", 1)).toBeNull();
  });

  it("reports a launch's end under what the machine opened it as, while its slot still holds it", async () => {
    const { ports, steps, carry } = rig();
    expect(steps.exitReport("pane-1", 1)).toBeNull();
    await carry(fresh, PLAN);
    await carry(open, OPEN);
    expect(steps.exitReport("pane-1", null)).toEqual({ workspace: "ws-a", pane: "pane-1", run: 4, open: OPEN, code: null, postbackMark: 2, postbacks: 5 });
    vi.mocked(ports.opened).mockReturnValue({ op: 12, index: 0 });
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
