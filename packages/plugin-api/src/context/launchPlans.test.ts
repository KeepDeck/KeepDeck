import { describe, expect, it, vi } from "vitest";
import { launchPlans, yoloFloor, yoloSwitch, type LaunchAdapter } from "./launchPlans";
import type { ForkPlanInput, ResumePlanInput, SpawnPlanInput, SpawnPlanOutput } from "./agents";

const input: SpawnPlanInput = { paneId: "p", workspace: { id: "w", instance: "i" }, cwd: "/repo" };
const resumeInput: ResumePlanInput = { ...input, sessionId: "s1" };
const forkInput: ForkPlanInput = { ...input, sessionId: "s1", sourceCwd: "/repo" };
const output = (): SpawnPlanOutput => ({ command: "cli", args: [], env: [] });

/** An adapter whose stage carries `--common` and settles the launch when told. */
function adapter(settled = false): LaunchAdapter & { fork: ReturnType<typeof vi.fn> } {
  return {
    stage: (_input, out) => {
      out.args.push("--common");
      return settled;
    },
    resume: (i) => ["--resume", i.sessionId],
    fork: vi.fn(async (i: ForkPlanInput) => ["--fork", i.sessionId]),
  };
}

describe("launchPlans", () => {
  it("passes the staged launch and the pane to the fork operation exactly once", async () => {
    const cli = adapter();
    const stage = vi.fn(cli.stage);
    const fork = vi.fn((request: ForkPlanInput, staged: Readonly<SpawnPlanOutput>) => {
      expect(request.paneId).toBe("p");
      expect(staged.args).toEqual(["--common"]);
      return ["--fork", request.sessionId];
    });
    const plan = output();
    await launchPlans({ ...cli, stage, fork })["fork.plan"](forkInput, plan);
    expect(stage).toHaveBeenCalledOnce();
    expect(fork).toHaveBeenCalledOnce();
    expect(plan.args).toEqual(["--common", "--fork", "s1"]);
  });

  it("carries the common part on every launch, then names the session", async () => {
    const plans = launchPlans(adapter());
    const spawn = output();
    await plans["spawn.plan"](input, spawn);
    expect(spawn.args).toEqual(["--common"]);

    const resume = output();
    await plans["resume.plan"](resumeInput, resume);
    expect(resume.args).toEqual(["--common", "--resume", "s1"]);

    const fork = output();
    await plans["fork.plan"](forkInput, fork);
    expect(fork.args).toEqual(["--common", "--fork", "s1"]);
  });

  it("waits for a resume that has something to check first, and passes on its refusal", async () => {
    // A CLI that would open a session it cannot find as something else asks
    // its store before naming it; a refusal is the resume's error.
    const asking = { ...adapter(), resume: async (i: ResumePlanInput) => ["--resume", i.sessionId] };
    const resume = output();
    await launchPlans(asking)["resume.plan"](resumeInput, resume);
    expect(resume.args).toEqual(["--common", "--resume", "s1"]);

    const refusing = {
      ...adapter(),
      resume: async () => {
        throw new Error("recorded by another release");
      },
    };
    await expect(
      launchPlans(refusing)["resume.plan"](resumeInput, output()),
    ).rejects.toThrow("recorded by another release");
  });

  it("names no session and runs no fork surgery once the stage settled the launch", async () => {
    // A remote attach replaces the whole invocation: continuity is the
    // server's, and a store surgery here would touch a store nobody opens.
    const settled = adapter(true);
    const plans = launchPlans(settled);
    const resume = output();
    await plans["resume.plan"](resumeInput, resume);
    expect(resume.args).toEqual(["--common"]);
    const fork = output();
    await plans["fork.plan"](forkInput, fork);
    expect(fork.args).toEqual(["--common"]);
    expect(settled.fork).not.toHaveBeenCalled();
  });

  it("hands the host what a fork's surgery needs only for its start", async () => {
    const scaffolded = {
      ...adapter(),
      fork: vi.fn(async () => ({
        args: ["--fork", "s1"],
        discard: { onceStarted: ["/store/T.jsonl"], ifNeverStarted: ["/store/T.jsonl", "/store/F"] },
      })),
    };
    const fork = output();
    await launchPlans(scaffolded)["fork.plan"](forkInput, fork);
    expect(fork.args).toEqual(["--common", "--fork", "s1"]);
    expect(fork.discard).toEqual({
      onceStarted: ["/store/T.jsonl"],
      ifNeverStarted: ["/store/T.jsonl", "/store/F"],
    });
  });

  it("opens a recorded session with the environment its own reporter reads", async () => {
    // opencode 2.x runs its plugins in a child process that never sees `-s`;
    // only the environment reaches it, so the session is named there too.
    const named = { ...adapter(), resume: (i: ResumePlanInput) => ({ args: ["-s", i.sessionId], env: [["WHICH", i.sessionId]] as const }) };
    const resume = output();
    await launchPlans(named)["resume.plan"](resumeInput, resume);
    expect(resume.args).toEqual(["--common", "-s", "s1"]);
    expect(resume.env).toEqual([["WHICH", "s1"]]);
  });

  it("makes a new conversation on a chosen model before the terminal, and says the plan carries it", async () => {
    const modelChoice = { id: "alpha", effort: "high" };
    const start = vi.fn<NonNullable<LaunchAdapter["start"]>>(async (_input, staged) => {
      expect(staged.args).toEqual(["--common"]);
      return { args: ["-s", "made"], env: [["WHICH", "made"]] };
    });
    const cli = { ...adapter(), start };
    const chosen = output();
    await launchPlans(cli)["spawn.plan"]({ ...input, modelChoice }, chosen);
    expect(chosen).toEqual({
      command: "cli",
      args: ["--common", "-s", "made"],
      env: [["WHICH", "made"]],
      modelDelivery: { choice: modelChoice, via: "process" },
    });
    expect(start).toHaveBeenCalledExactlyOnceWith({ ...input, modelChoice }, chosen);

    const plain = output();
    await launchPlans(cli)["spawn.plan"](input, plain);
    expect(plain).toEqual({ command: "cli", args: ["--common"], env: [] });
    expect(start).toHaveBeenCalledOnce();
  });

  it("claims no model for a CLI that has no such start, for a settled launch, or for a start that failed", async () => {
    const chosen = { ...input, modelChoice: { id: "alpha" } };
    const start = vi.fn(async () => {
      throw new Error("no such model");
    });
    const [without, settled, failed] = [output(), output(), output()];
    await launchPlans(adapter())["spawn.plan"](chosen, without);
    await launchPlans({ ...adapter(true), start })["spawn.plan"](chosen, settled);
    expect(start).not.toHaveBeenCalled();
    await expect(launchPlans({ ...adapter(), start })["spawn.plan"](chosen, failed)).rejects.toThrow("no such model");
    for (const plan of [without, settled, failed]) expect(plan.modelDelivery).toBeUndefined();
  });

  it("lets a failed fork surgery reject the plan", async () => {
    const failing = { ...adapter(), fork: vi.fn(async () => { throw new Error("disk full"); }) };
    await expect(
      launchPlans(failing)["fork.plan"](forkInput, output()),
    ).rejects.toThrow("disk full");
  });
});

describe("yoloSwitch", () => {
  it("hands out the CLI's switch for a launch asked for YOLO, and says the plan starts in it", () => {
    const out = output();
    expect(yoloSwitch({ yolo: true }, out, ["--yolo"])).toEqual(["--yolo"]);
    expect(out.yolo).toBe(true);
  });

  it("hands out nothing, and says nothing, for a launch not asked for it", () => {
    const out = output();
    expect(yoloSwitch({}, out, ["--yolo"])).toEqual([]);
    expect(out.yolo).toBeUndefined();
  });
});

describe("yoloFloor", () => {
  it("is a bare floor that keeps the YOLO a launch was asked for, and says so", async () => {
    const asked = output();
    await yoloFloor(["--yolo"])({ ...input, yolo: true }, asked);
    expect(asked.args).toEqual(["--yolo"]);
    expect(asked.yolo).toBe(true);

    const plain = output();
    await yoloFloor(["--yolo"])(input, plain);
    expect(plain.args).toEqual([]);
    expect(plain.yolo).toBeUndefined();
  });
});
