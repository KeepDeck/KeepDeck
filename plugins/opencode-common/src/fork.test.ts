import { forkService } from "./forkService.test-support";
import { describe, expect, it, vi } from "vitest";
import type { CommandRun } from "./exec";
import {
  fakeOpencode,
  v1Session,
  v2Session,
  V1_ERROR,
  type FakeOpencodeOptions,
  type FakeRun,
} from "./fakeOpencode.test-support";
import { forkInto, type ForkRequest } from "./fork";
import { isV2Export } from "./rekey";
import { recipeV1, recipeV2 } from "./forkRecipe";

/**
 * The fork's core over a fake opencode of each generation: the order of the
 * steps, where each runs, and that every failure is a refusal in words —
 * never a fork somewhere else.
 */
const SRC = "ses_0db9e24cbffej1WlbsRKynAHf3";
const TARGET = "/repo/target";
const SCRATCH = "/tmp/keepdeck-opencode/fork-pane-7.json";

const request: ForkRequest = {
  paneId: "pane-7",
  cwd: TARGET,
  sessionId: SRC,
  missing: "opencode 1.19.3 has no session.",
};

const v1 = (options: Partial<FakeOpencodeOptions> = {}) =>
  fakeOpencode({ generation: 1, sessions: { [SRC]: v1Session(SRC, "/repo/source") }, ...options });
const v2 = (options: Partial<FakeOpencodeOptions> = {}) => {
  const fake = fakeOpencode({ generation: 2, sessions: { [SRC]: v2Session(SRC, "/repo/source") }, ...options });
  fake.ports.service = forkService;
  return fake;
};

/** The verb of a run: `export`/`import` on 1.x, `session export`/… on 2.x. */
const verb = (run: FakeRun) => run.args.find((arg) => arg === "export" || arg === "import");
/** An export of the clone, not of the source: before the import, the check
 * that its id is free; after it, the read-back. */
const isCloneExport = (run: FakeRun) => verb(run) === "export" && !run.args.includes(SRC);
const isReadBack = (run: FakeRun, before: readonly FakeRun[]) =>
  isCloneExport(run) && before.some((earlier) => verb(earlier) === "import");
const readBacks = (runs: readonly FakeRun[]) =>
  runs.filter((run, i) => isReadBack(run, runs.slice(0, i)));

const ok = (text: string): CommandRun => ({ text, code: 0 });

describe("a 1.x fork", () => {
  it("exports, imports and reads the clone back, all FROM the target, and answers the clone's id", async () => {
    const fake = v1();
    const id = await forkInto(fake.ports, recipeV1, request);

    expect(id).not.toBe(SRC);
    expect(fake.runs).toEqual([
      { args: ["export", SRC], cwd: TARGET },
      // The minted id is free: what the import leaves under it is the fork's.
      { args: ["export", id], cwd: TARGET },
      // 1.x records the directory the import runs IN.
      { args: ["import", SCRATCH], cwd: TARGET },
      { args: ["export", id], cwd: TARGET },
    ]);
  });

  it("lands a clone whose answers name the clone's own turns — not the source's", async () => {
    const fake = v1();
    const id = await forkInto(fake.ports, recipeV1, request);
    const landed = fake.sessions.get(id);
    expect(landed).toMatchObject({ info: { id, directory: TARGET } });
    const json = JSON.stringify(landed);
    for (const message of v1Session(SRC, "").messages) expect(json).not.toContain(message.info.id);
    // The source is as it was.
    expect(fake.sessions.get(SRC)).toEqual(v1Session(SRC, "/repo/source"));
  });

  it("removes the scratch — it held the whole conversation — on success and on failure", async () => {
    const fine = v1();
    await forkInto(fine.ports, recipeV1, request);
    expect(fine.removed).toEqual([SCRATCH]);
    expect(fine.files.size).toBe(0);

    const broken = v1({ answer: (run) => (verb(run) === "import" ? { text: "boom\r\n", code: 1 } : undefined) });
    await expect(forkInto(broken.ports, recipeV1, request)).rejects.toThrow("The copy failed");
    expect(broken.removed).toEqual([SCRATCH]);
  });

  it("refuses a session this opencode does not have, in the words it was given — and imports nothing", async () => {
    const fake = fakeOpencode({ generation: 1 });
    await expect(forkInto(fake.ports, recipeV1, request)).rejects.toThrow(request.missing);
    expect(fake.runs.map(verb)).toEqual(["export"]);
  });

  it("refuses a target that does not exist — it never forks elsewhere", async () => {
    const fake = v1({ exists: () => false });
    await expect(forkInto(fake.ports, recipeV1, request)).rejects.toThrow(
      `The fork target ${TARGET} does not exist.`,
    );
    expect(fake.runs).toEqual([]);
  });

  it("refuses an export that is not a 1.x session, before anything is written", async () => {
    const fake = v1({ answer: (run) => (verb(run) === "export" ? ok("nothing here\r\n") : undefined) });
    await expect(forkInto(fake.ports, recipeV1, request)).rejects.toThrow("The copy failed");
    expect(fake.files.size).toBe(0);
    expect(fake.runs.map(verb)).toEqual(["export"]);
  });

  it("does not take the import's word for it: a claimed import whose clone is empty is refused", async () => {
    // Measured on 1.19.3: an import that kept the source's message ids exits
    // 0, says `Imported session: <new>`, and the clone has no messages.
    const fake = v1({
      answer: (run, before) =>
        isReadBack(run, before)
          ? ok(`Exporting session: x\r\n${JSON.stringify({ ...v1Session(run.args[1] ?? "", TARGET), messages: [] })}`)
          : undefined,
    });
    await expect(forkInto(fake.ports, recipeV1, request)).rejects.toThrow(/The copy failed: the clone lost message/);
  });

  it("refuses a clone that landed in another directory", async () => {
    const fake = v1({
      answer: (run, before) =>
        isReadBack(run, before) ? ok(JSON.stringify(v1Session(run.args[1] ?? "", "/repo/source"))) : undefined,
    });
    await expect(forkInto(fake.ports, recipeV1, request)).rejects.toThrow(
      `the clone landed in /repo/source, not ${TARGET}`,
    );
  });

  it("refuses a clone whose answer still names the source's turn", async () => {
    const fake = v1({
      answer: (run, before) => {
        if (!isReadBack(run, before)) return undefined;
        const landed = fake.sessions.get(run.args[1] ?? "");
        const copy = JSON.parse(JSON.stringify(landed));
        copy.messages[1].info.parentID = "msg_f2461db4d001rzij8gRRPwcFG1";
        return ok(JSON.stringify(copy));
      },
    });
    await expect(forkInto(fake.ports, recipeV1, request)).rejects.toThrow("answers another turn");
  });

  it("accepts a clone that left out an answer that never finished", async () => {
    // Export and import carry what was written whole; the unfinished tail is
    // the one thing a clone may lack.
    const source = v1Session(SRC, "/repo/source");
    const unfinished = structuredClone(source.messages[1]);
    unfinished.info.id = "msg_f2461db5b001uNFINISHEDtail0";
    unfinished.info.time = { created: 1792899000400, completed: 0 };
    unfinished.parts = [];
    const withTail = { ...source, messages: [...source.messages, unfinished] };
    const fake = fakeOpencode({
      generation: 1,
      sessions: { [SRC]: withTail },
      answer: (run, before) => {
        if (!isReadBack(run, before)) return undefined;
        const landed = JSON.parse(JSON.stringify(fake.sessions.get(run.args[1] ?? "")));
        landed.messages = landed.messages.slice(0, 2);
        return ok(JSON.stringify(landed));
      },
    });
    await expect(forkInto(fake.ports, recipeV1, request)).resolves.toMatch(/^ses_/);
  });

  it("reads back once more when the store was locked — and refuses when it stays locked", async () => {
    // Measured on 1.19.3: an export right after the import answered
    // `database is locked`, and a second one read the clone.
    const locked = { text: `${V1_ERROR}Unexpected error\r\n\r\ndatabase is locked\r\n`, code: 1 };
    let lockedOnce = false;
    const once = v1({
      answer: (run, before) => {
        if (!isReadBack(run, before) || lockedOnce) return undefined;
        lockedOnce = true;
        return locked;
      },
    });
    await expect(forkInto(once.ports, recipeV1, request)).resolves.toMatch(/^ses_/);
    expect(readBacks(once.runs)).toHaveLength(2);

    const always = v1({ answer: (run, before) => (isReadBack(run, before) ? locked : undefined) });
    await expect(forkInto(always.ports, recipeV1, request)).rejects.toThrow("could not be read back");
    expect(readBacks(always.runs)).toHaveLength(2);
  });

  it("deletes the clone it imported when it refuses the fork after all — only the clone, never the source", async () => {
    // Measured: a read-back that failed (a locked store) left the imported
    // clone behind as a stray session in the user's history.
    const fake = v1({
      answer: (run, before) =>
        isReadBack(run, before) ? { text: "database is locked\r\n", code: 1 } : undefined,
    });
    await expect(forkInto(fake.ports, recipeV1, request)).rejects.toThrow("could not be read back");
    const deleted = fake.runs[fake.runs.length - 1];
    expect(deleted?.args.slice(0, 2)).toEqual(["session", "delete"]);
    expect(deleted?.args[2]).not.toBe(SRC);
    expect([...fake.sessions.keys()]).toEqual([SRC]);
    expect(fake.sessions.get(SRC)).toEqual(v1Session(SRC, "/repo/source"));
  });

  it("keeps its refusal when the clone cannot be deleted, and says so in the log", async () => {
    const fake = v1({
      answer: (run, before) => {
        if (isReadBack(run, before)) return { text: "database is locked\r\n", code: 1 };
        if (run.args[1] === "delete") return { text: "database is locked\r\n", code: 1 };
        return undefined;
      },
    });
    await expect(forkInto(fake.ports, recipeV1, request)).rejects.toThrow("could not be read back");
    expect(fake.warns.join("\n")).toMatch(/clone ses_\S+ was not deleted: database is locked/);
  });

  it("deletes nothing when it refuses before the import ran", async () => {
    const fake = v1({ answer: (run) => (verb(run) === "export" ? ok("nothing here\r\n") : undefined) });
    await expect(forkInto(fake.ports, recipeV1, request)).rejects.toThrow("The copy failed");
    expect(fake.runs.some((run) => run.args[1] === "delete")).toBe(false);
  });

  it("refuses an import that did not name the clone", async () => {
    const fake = v1({ answer: (run) => (verb(run) === "import" ? ok("done\r\n") : undefined) });
    await expect(forkInto(fake.ports, recipeV1, request)).rejects.toThrow("did not import");
  });
});

describe("a 2.x fork", () => {
  it("refuses a missing or unusable server lease before any command or write", async () => {
    for (const service of [
      undefined,
      { ...forkService, handoff: "" },
      { ...forkService, clientFlag: "--connect" },
    ]) {
      const fake = v2();
      fake.ports.service = service;
      await expect(forkInto(fake.ports, recipeV2, request)).rejects.toThrow("shared OpenCode server");
      expect(fake.runs).toEqual([]);
      expect(fake.files.size).toBe(0);
    }
  });

  it("runs 2.x's session commands, with the same lease, from the target — and believes the exact success line", async () => {
    const fake = v2();
    const spawn = vi.spyOn(fake.ports.services.sessions, "spawn");
    const id = await forkInto(fake.ports, recipeV2, { ...request, missing: "gone" });

    expect(id).not.toBe(SRC);
    expect(fake.runs).toEqual([
      { args: ["session", "export", SRC], cwd: TARGET },
      { args: ["session", "export", id], cwd: TARGET },
      {
        args: ["session", "import", SCRATCH, "--directory", TARGET],
        cwd: TARGET,
      },
    ]);
    expect(fake.sessions.get(id)).toMatchObject({ info: { id, location: { directory: TARGET } } });
    expect(fake.removed).toEqual([SCRATCH]);
    for (const [options] of spawn.mock.calls) {
      expect(options).toMatchObject({ command: "opencode", service: forkService });
      expect(options.args).not.toContain("--server");
      expect(options.args).not.toContain("--standalone");
    }
  });

  it("cancels after staging without submitting the import", async () => {
    const fake = v2();
    const onRollback = vi.fn();
    await expect(forkInto(fake.ports, recipeV2, {
      ...request, preparation: { handoff: "operation-1", cancelled: () => fake.files.size > 0, onRollback },
    })).rejects.toThrow("cancelled");
    expect(fake.removed).toEqual([SCRATCH]);
    expect(fake.runs.map(verb)).toEqual(["export", "export"]);
    expect(onRollback).not.toHaveBeenCalled();
    expect([...fake.sessions.keys()]).toEqual([SRC]);
  });

  it.each([true, false])("verifies ownership again before rollback (replaced=%s)", async (replaced) => {
    const fake = v2();
    const onRollback = vi.fn<(undo: (unbound: () => boolean) => Promise<void>) => void>();
    const id = await forkInto(fake.ports, recipeV2, {
      ...request, preparation: { handoff: "operation-1", cancelled: () => false, onRollback },
    });
    if (replaced) fake.sessions.set(id, v2Session(id, TARGET));
    expect(onRollback).toHaveBeenCalledOnce();
    await onRollback.mock.calls[0][0](() => true);
    expect(fake.sessions.has(id)).toBe(replaced);
    expect(fake.sessions.get(SRC)).toEqual(v2Session(SRC, "/repo/source"));
    expect(fake.runs.filter(run => run.args[1] === "delete").map(run => run.args[2]))
      .toEqual(replaced ? [] : [id]);
  });

  it.each(["edited", "bound"])("keeps a clone that was %s before deletion", async (reason) => {
    const fake = v2();
    const onRollback = vi.fn<(undo: (unbound: () => boolean) => Promise<void>) => void>();
    const id = await forkInto(fake.ports, recipeV2, {
      ...request, preparation: { handoff: "operation-1", cancelled: () => false, onRollback },
    });
    if (reason === "edited") {
      const session = fake.sessions.get(id);
      if (!isV2Export(session)) throw new Error("Missing session");
      session.messages[0].text = "new content under the original ID";
    }
    await onRollback.mock.calls[0][0](() => reason !== "bound");
    expect(fake.sessions.has(id)).toBe(true);
    expect(fake.runs.some(run => run.args[1] === "delete")).toBe(false);
  });

  it("accepts reordered object fields in the server export", async () => {
    const fake = v2();
    const onRollback = vi.fn<(undo: (unbound: () => boolean) => Promise<void>) => void>();
    const id = await forkInto(fake.ports, recipeV2, {
      ...request, preparation: { handoff: "operation-1", cancelled: () => false, onRollback },
    });
    const copy = fake.sessions.get(id);
    if (!isV2Export(copy)) throw new Error("Missing session");
    copy.messages[0] = { text: copy.messages[0].text, ...copy.messages[0] };
    await onRollback.mock.calls[0][0](() => true);
    expect(fake.sessions.has(id)).toBe(false);
  });

  it("reconciles an import whose reply was lost without repeating the write", async () => {
    const fake = v2();
    const run = fake.ports.services.sessions.spawn;
    vi.spyOn(fake.ports.services.sessions, "spawn").mockImplementation((opts, emit) =>
      run(opts, (event) => {
        if (opts.args?.[1] !== "import" || event.type === "exit") emit(event);
      }),
    );
    const onRollback = vi.fn();
    const id = await forkInto(fake.ports, recipeV2, {
      ...request, preparation: { handoff: "operation-1", cancelled: () => false, onRollback },
    });
    expect(onRollback).toHaveBeenCalledOnce();
    expect(fake.sessions.has(id)).toBe(true);
    expect(fake.runs.map(verb)).toEqual(["export", "export", "import", "export"]);
    expect(fake.removed).toEqual([SCRATCH]);
  });

  it("never deletes or opens another client's session after an ambiguous error", async () => {
    const fake = v2({
      answer: (run, before) => {
        if (verb(run) === "import") return { code: 1, text: "connection lost" };
        if (isReadBack(run, before)) return ok(JSON.stringify(v2Session(run.args[2] ?? "", TARGET)));
        return undefined;
      },
    });
    const onRollback = vi.fn();
    await expect(forkInto(fake.ports, recipeV2, {
      ...request, preparation: { handoff: "operation-1", cancelled: () => false, onRollback },
    })).rejects.toThrow("connection lost");
    expect(onRollback).not.toHaveBeenCalled();
    expect(fake.runs.map(verb)).toEqual(["export", "export", "import", "export"]);
    expect(fake.removed).toEqual([SCRATCH]);
  });

  it("refuses a collision: 2.x exits 0 and says `Session already exists`", async () => {
    const fake = v2({
      answer: (run) => (verb(run) === "import" ? ok("Session already exists\r\n") : undefined),
    });
    await expect(forkInto(fake.ports, recipeV2, request)).rejects.toThrow("already exists");
  });

  it("deletes nothing on a collision — the session under that id is somebody else's", async () => {
    // Measured live (task-464): deleting the minted id after `Session already
    // exists` deleted the session that already had it.
    const fake = v2({
      answer: (run) => (verb(run) === "import" ? ok("Session already exists\r\n") : undefined),
    });
    await expect(forkInto(fake.ports, recipeV2, request)).rejects.toThrow("already exists");
    expect(fake.runs.some((run) => run.args[1] === "delete")).toBe(false);
  });

  it("refuses before importing when the minted id is already taken", async () => {
    const fake = v2({
      answer: (run, before) =>
        isCloneExport(run) && !isReadBack(run, before)
          ? ok(JSON.stringify(v2Session(run.args[2] ?? "", "/elsewhere")))
          : undefined,
    });
    await expect(forkInto(fake.ports, recipeV2, request)).rejects.toThrow("is not free");
    expect(fake.runs.some((run) => verb(run) === "import" || run.args[1] === "delete")).toBe(false);
  });

  it("refuses an import that exited 0 without its success line", async () => {
    const fake = v2({ answer: (run) => (verb(run) === "import" ? ok("") : undefined) });
    await expect(forkInto(fake.ports, recipeV2, request)).rejects.toThrow("did not import");
  });

  it("refuses a session 2.x does not have, and a 1.x document from its export", async () => {
    const missing = v2({ sessions: {} });
    await expect(forkInto(missing.ports, recipeV2, request)).rejects.toThrow(request.missing);

    const wrong = v2({
      answer: (run) => (verb(run) === "export" ? ok(JSON.stringify(v1Session(SRC, "/x"))) : undefined),
    });
    await expect(forkInto(wrong.ports, recipeV2, request)).rejects.toThrow("not print a 2.x session");
  });
});

describe("a command that never exits", () => {
  it("is killed after the timeout, and the fork refused", async () => {
    vi.useFakeTimers();
    try {
      const fake = v1({ hang: (run) => verb(run) === "export" });
      const forking = forkInto(fake.ports, recipeV1, request);
      forking.catch(() => {});
      await vi.advanceTimersByTimeAsync(60_000);
      await expect(forking).rejects.toThrow(/The copy failed: opencode export .* timed out/);
      expect(fake.kills.count).toBe(1);
    } finally {
      vi.useRealTimers();
    }
  });

  it("an import that hangs is over BEFORE the scratch it reads is removed", async () => {
    vi.useFakeTimers();
    try {
      const fake = v1({ hang: (run) => verb(run) === "import" });
      const forking = forkInto(fake.ports, recipeV1, request);
      forking.catch(() => {});
      await vi.advanceTimersByTimeAsync(60_000);
      await expect(forking).rejects.toThrow(/The copy failed: opencode import .* timed out/);
      const stopped = fake.order.findIndex((step) => step.startsWith("stopped import"));
      expect(stopped).toBeGreaterThanOrEqual(0);
      expect(fake.order.indexOf(`removed ${SCRATCH}`)).toBeGreaterThan(stopped);
    } finally {
      vi.useRealTimers();
    }
  });

  it("waits for a spawn still on its way at the timeout, and stops it before the refusal", async () => {
    vi.useFakeTimers();
    try {
      let started: () => void = () => {};
      const fake = v1({
        hang: (run) => verb(run) === "export",
        spawnAfter: (run) => (verb(run) === "export" ? new Promise<void>((resolve) => (started = resolve)) : undefined),
      });
      let refused = false;
      const forking = forkInto(fake.ports, recipeV1, request);
      forking.catch(() => (refused = true));
      await vi.advanceTimersByTimeAsync(60_000);
      expect(refused).toBe(false);
      started();
      await expect(forking).rejects.toThrow(/timed out/);
      expect(fake.kills.count).toBe(1);
    } finally {
      vi.useRealTimers();
    }
  });

  it("keeps the clone and the scratch when the hung import's stop cannot be confirmed", async () => {
    vi.useFakeTimers();
    try {
      const fake = v1({ hang: (run) => verb(run) === "import", unconfirmed: (run) => verb(run) === "import" });
      const forking = forkInto(fake.ports, recipeV1, request);
      forking.catch(() => {});
      await vi.advanceTimersByTimeAsync(60_000);
      await expect(forking).rejects.toThrow(/its stop could not be confirmed/);
      expect(fake.removed).toEqual([]);
      expect(fake.runs.some((run) => run.args.includes("delete"))).toBe(false);
      expect(fake.warns.some((warn) => warn.includes("may still be running"))).toBe(true);
    } finally {
      vi.useRealTimers();
    }
  });
});
