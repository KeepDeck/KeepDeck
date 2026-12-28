import { invoke } from "@tauri-apps/api/core";
import { describe, expect, expectTypeOf, it, vi } from "vitest";
import type { GitFailure, GitNotice, GitScope, GitSnapshot } from "@keepdeck/plugin-api";
import type { GitFailure as WireFailure } from "../../ipc/generated/gitOperations/GitFailure";
import type { GitNotice as WireNotice } from "../../ipc/generated/gitOperations/GitNotice";
import type { GitSnapshot as WireSnapshot } from "../../ipc/generated/gitOperations/GitSnapshot";
import type { GitScope as WireScope } from "../../ipc/generated/gitOperations/GitScope";
import { gitOperations } from "../../ipc/gitOperations";
import { createGitOperations } from "./gitOperations";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

const workspace = { id: "ws", instance: "instance" };
const revoked = { ok: false, error: "revoked" };
const result = (scope: string): GitScope => ({
  scope, extent: "checkout", linked: false, head: { kind: "unborn", branch: "main" },
});

const snapshot = (scope: string): GitSnapshot => ({
  scope, version: "v", head: result(scope).head, changes: [], repository: null,
});

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (error: unknown) => void;
  const promise = new Promise<T>((done, fail) => { resolve = done; reject = fail; });
  return { promise, resolve, reject };
}

function fixture() {
  const root = {
    instance: workspace.instance, cwd: "/private", assignedAt: 4,
    teams: { review: { cwd: "/other", assignedAt: 8 } },
  };
  const roots = new Map([[workspace.id, root]]);
  const ipc = {
    bind: vi.fn<typeof gitOperations.bind>().mockResolvedValue("owner"),
    revoke: vi.fn<typeof gitOperations.revoke>().mockResolvedValue(undefined),
    discover: vi.fn<typeof gitOperations.discover>().mockResolvedValue(result("first")),
    wait: vi.fn<typeof gitOperations.wait>().mockResolvedValue("changed"),
    snapshot: vi.fn<typeof gitOperations.snapshot>().mockResolvedValue(snapshot("first")),
  };
  const open = createGitOperations(() => roots, ipc);
  const first = open(() => true);
  return { ipc, root, roots, open, first, service: first.service };
}

describe("Git activation and scope", () => {
  it("passes only the host's stamps, activation key and ordered selections across IPC", async () => {
    expectTypeOf<GitNotice>().toEqualTypeOf<WireNotice>();
    expectTypeOf<GitSnapshot>().toEqualTypeOf<WireSnapshot>();
    expectTypeOf<GitScope>().toEqualTypeOf<WireScope>();
    expectTypeOf<GitFailure>().toEqualTypeOf<WireFailure>();
    const { roots } = fixture();
    const bridge = vi.mocked(invoke);
    bridge.mockResolvedValueOnce("owner").mockResolvedValueOnce(result("a")).mockResolvedValueOnce(result("b"))
      .mockResolvedValueOnce(snapshot("b")).mockResolvedValueOnce("changed");
    const { service } = createGitOperations(() => roots)(() => true);
    const supplied = { ...workspace, cwd: "/forged", owner: "forged", assignedAt: 300 };
    expect(await service.discover(supplied, "review")).toEqual({ ok: true, value: result("a") });
    expect(await service.discover(supplied)).toEqual({ ok: true, value: result("b") });
    expect(await service.snapshot("b")).toEqual({ ok: true, value: snapshot("b") });
    expect(await service.waitForChange("b")).toEqual({ ok: true, value: "changed" });
    const target = { workspace: "ws", instance: "instance", assignedAt: 4 };
    expect(bridge.mock.calls).toEqual([
      ["git_operations_bind"],
      ["git_operations_discover", { owner: "owner", selection: 1, target: { ...target, team: { id: "review", assignedAt: 8 } } }],
      ["git_operations_discover", { owner: "owner", selection: 2, target: { ...target, team: null } }],
      ["git_operations_snapshot", { owner: "owner", scope: "b" }],
      ["git_operations_wait", { owner: "owner", scope: "b" }],
    ]);
  });

  it("revokes a late bind before binding a replacement and never starts the retired probe", async () => {
    const { first, ipc, open } = fixture();
    const bound = deferred<string>();
    const entered = deferred<void>();
    const release = deferred<void>();
    const releasing = deferred<void>();
    ipc.bind.mockImplementationOnce(() => { entered.resolve(); return bound.promise; });
    ipc.revoke.mockImplementationOnce(() => { releasing.resolve(); return release.promise; });
    const stale = first.service.discover(workspace);
    await entered.promise;
    first.revoke();
    const second = open(() => true).service.discover(workspace);
    bound.resolve("late");
    await releasing.promise;
    expect(ipc.revoke).toHaveBeenCalledWith("late");
    expect(ipc.bind).toHaveBeenCalledOnce();
    expect(ipc.discover).not.toHaveBeenCalled();
    release.resolve();
    expect(await stale).toEqual(revoked);
    expect((await second).ok).toBe(true);
    expect(ipc.discover).toHaveBeenCalledExactlyOnceWith("owner", expect.anything(), 1);
  });

  it("does not overwrite the latest scope when two discoveries settle in reverse order", async () => {
    const { ipc, service } = fixture();
    const slow = deferred<GitScope>();
    const entered = deferred<void>();
    ipc.discover.mockImplementationOnce(() => { entered.resolve(); return slow.promise; });
    const prior = service.discover(workspace, "review");
    await entered.promise;
    expect((await service.discover(workspace)).ok).toBe(true);
    slow.resolve(result("late"));
    expect(await prior).toEqual(revoked);
    expect(ipc.discover.mock.calls.map((call) => call[2])).toEqual([1, 2]);
    expect(await service.snapshot("late")).toEqual(revoked);
    expect((await service.snapshot("first")).ok).toBe(true);
    expect(ipc.bind).toHaveBeenCalledOnce();
  });

  it("keeps a single wait alongside a read and retires both when the scope closes", async () => {
    const { ipc, service } = fixture();
    await service.discover(workspace);
    const notice = deferred<"changed">();
    const waiting = deferred<void>();
    ipc.wait.mockImplementationOnce(() => { waiting.resolve(); return notice.promise; });
    const first = service.waitForChange("first");
    await waiting.promise;
    expect(await service.waitForChange("first")).toEqual({ ok: false, error: "busy" });
    service.close("stale");
    const slow = deferred<GitSnapshot>();
    const started = deferred<void>();
    ipc.snapshot.mockImplementationOnce(() => { started.resolve(); return slow.promise; });
    const read = service.snapshot("first");
    await started.promise;
    expect(await service.snapshot("first")).toEqual({ ok: false, error: "busy" });
    service.close("first");
    notice.resolve("changed");
    slow.resolve(snapshot("first"));
    expect(await first).toEqual(revoked);
    expect(await read).toEqual(revoked);
    expect(ipc.revoke).toHaveBeenCalledExactlyOnceWith("owner");
    expect(await service.waitForChange("first")).toEqual(revoked);
  });

  it.each(["wait", "read"])("preserves the cause of an invalidated read when %s arrives first", async (order) => {
    const { ipc, service } = fixture();
    await service.discover(workspace);
    const wait = deferred<never>();
    const read = deferred<never>();
    const waiting = deferred<void>();
    const reading = deferred<void>();
    ipc.wait.mockImplementationOnce(async () => { waiting.resolve(); return wait.promise; });
    ipc.snapshot.mockImplementationOnce(async () => { reading.resolve(); return read.promise; });
    const first = service.waitForChange("first");
    const second = service.snapshot("first");
    await Promise.all([waiting.promise, reading.promise]);
    const changed = { ok: false, error: "changed" };
    const [early, late] = order === "wait" ? [wait, read] : [read, wait];
    early.reject("changed");
    expect(await (order === "wait" ? first : second)).toEqual(changed);
    late.reject("changed");
    expect(await (order === "wait" ? second : first)).toEqual(changed);
    expect(await service.snapshot("first")).toEqual(revoked);
  });

  it("drops a pending snapshot after a new selection even in the same workspace", async () => {
    const { ipc, service } = fixture();
    await service.discover(workspace);
    const slow = deferred<GitSnapshot>();
    const started = deferred<void>();
    ipc.snapshot.mockImplementationOnce(() => { started.resolve(); return slow.promise; });
    const pending = service.snapshot("first");
    await started.promise;
    ipc.discover.mockResolvedValueOnce(result("next"));
    await service.discover(workspace, "review");
    slow.resolve(snapshot("first"));
    expect(await pending).toEqual(revoked);
    expect(await service.snapshot("first")).toEqual(revoked);
    expect(ipc.snapshot).toHaveBeenCalledOnce();
  });

  it("forgets the previous selection on a failed discovery and refuses a missing team without fallback", async () => {
    const { ipc, service } = fixture();
    await service.discover(workspace);
    expect(await service.discover(workspace, "missing")).toEqual(revoked);
    expect(await service.snapshot("first")).toEqual(revoked);
    expect(await service.discover({ ...workspace, instance: "old" })).toEqual(revoked);
    expect(ipc.discover).toHaveBeenCalledOnce();
    expect(ipc.snapshot).not.toHaveBeenCalled();
    expect(ipc.revoke).toHaveBeenCalledExactlyOnceWith("owner");
    expect(ipc.bind).toHaveBeenCalledOnce();
    ipc.discover.mockRejectedValueOnce("notCheckout").mockRejectedValueOnce(new Error("/private"));
    expect(await service.discover(workspace)).toEqual({ ok: false, error: "notCheckout" });
    expect(await service.discover(workspace)).toEqual({ ok: false, error: "unavailable" });
  });

  it.each(["ready", "pending"])("retires a %s owner on local refusal before a rapid reselection", async (state) => {
    const { ipc, service } = fixture();
    const entered = deferred<void>();
    const bound = deferred<string>();
    ipc.bind.mockImplementationOnce(() => { entered.resolve(); return bound.promise; });
    const prior = service.discover(workspace);
    await entered.promise;
    if (state === "ready") {
      bound.resolve("old");
      expect((await prior).ok).toBe(true);
    }
    const refused = service.discover(workspace, "missing");
    const next = service.discover(workspace);
    bound.resolve("old");
    expect(await refused).toEqual(revoked);
    if (state === "pending") expect(await prior).toEqual(revoked);
    expect((await next).ok).toBe(true);
    expect(ipc.revoke).toHaveBeenCalledExactlyOnceWith("old");
    expect(ipc.revoke.mock.invocationCallOrder[0]).toBeLessThan(ipc.bind.mock.invocationCallOrder[1]);
    expect(ipc.discover).toHaveBeenLastCalledWith("owner", expect.anything(), 1);
    expect(ipc.discover).toHaveBeenCalledTimes(state === "ready" ? 2 : 1);
  });

  it("checks a team's original assignment after binding and the workspace again after snapshot completion", async () => {
    const { ipc, service, root } = fixture();
    ipc.bind.mockImplementationOnce(async () => { root.teams.review.assignedAt++; return "owner"; });
    expect(await service.discover(workspace, "review")).toEqual(revoked);
    expect(ipc.discover).not.toHaveBeenCalled();
    await service.discover(workspace);
    ipc.snapshot.mockRejectedValueOnce("busy").mockImplementationOnce(async () => {
      root.assignedAt++;
      return snapshot("first");
    });
    expect(await service.snapshot("first")).toEqual({ ok: false, error: "busy" });
    expect(await service.snapshot("first")).toEqual(revoked);
    expect(await service.snapshot("first")).toEqual(revoked);
    expect(ipc.snapshot).toHaveBeenCalledTimes(2);
  });

  it("retries a failed revoke before any new bind", async () => {
    const { first, ipc, open } = fixture();
    await first.service.discover(workspace);
    ipc.revoke.mockRejectedValueOnce("unavailable").mockRejectedValueOnce("unavailable");
    first.revoke();
    const second = open(() => true);
    expect(await second.service.discover(workspace)).toEqual({ ok: false, error: "unavailable" });
    expect(ipc.bind).toHaveBeenCalledOnce();
    expect((await second.service.discover(workspace)).ok).toBe(true);
    expect(ipc.revoke.mock.calls).toEqual([["owner"], ["owner"], ["owner"]]);
  });
});
