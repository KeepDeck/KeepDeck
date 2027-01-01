import { invoke } from "@tauri-apps/api/core";
import { describe, expect, it } from "vitest";
import { fetchAppInfo, pathsAreImages } from "../../ipc/app";
import type { Heard } from "../../ipc/generated/lifecycle/Heard";
import type { StartFacts } from "../../ipc/generated/lifecycle/StartFacts";
import type { Versioned } from "../../ipc/generated/lifecycle/Versioned";
import type { WorkspaceFacts } from "../../ipc/generated/lifecycle/WorkspaceFacts";
import type { NotDriven } from "../../ipc/generated/pty/NotDriven";
import { askLease, bootHandshake, claimsOn, reportDeckSaved, sendStartFacts, subscribeLifecycle } from "../../ipc/lifecycle";
import { connectDeck, loadDeckState, quarantineDeckState, saveDeckState } from "../../ipc/state";
import { openSession } from "../../ipc/session";
import { createPtyManager } from "../../app/ptyManager";
import { useHost } from "./host";

/**
 * The host harness itself: the page's own IPC modules against the app
 * itself, on Tauri's test runtime in a process of its own. What these hold —
 * names, arguments, state, errors, channels, the real machines and a real
 * process — is what every test on the host stands on.
 */
describe("the host harness — the page's IPC against the app itself", () => {
  const host = useHost();

  const snapshots = (heard: Heard[]): Versioned[] => heard.flatMap((message) => (message.kind === "snapshot" ? [message.versioned] : []));

  const workspace = (cwd: string): WorkspaceFacts => ({
    id: "ws-1",
    name: "ws",
    mark: null,
    folders: [{ id: "root", path: cwd }],
    worktreeBase: null,
    archived: false,
    archiving: false,
    teams: [{ id: "team-1", at: { kind: "attached", cwd, branch: null } }],
    panes: [{ id: "pane-1", team: "team-1", remote: false, suspended: false }],
  });

  /** The page's first facts of its panes: its catalog not read yet, so the
   * machine starts nothing of its own. */
  const STARTS: StartFacts = { seq: 1, deckRev: 0, active: "ws-1", catalogReady: false, contextReady: false, workspaces: {}, panes: {} };

  it("answers a command the page calls by its name", async () => {
    expect(await fetchAppInfo()).toMatchObject({ name: "KeepDeck" });
  });

  it("hands a command the state the app manages", async () => {
    expect(await claimsOn(host().work)).toEqual([]);
  });

  it("gives the page a command's own failure as its rejection", async () => {
    const refused: NotDriven = { kind: "refused", refusal: "notLive" };
    await expect(invoke("pty_write", { id: 424242, data: [] })).rejects.toEqual(refused);
  });

  it("refuses a name the app does not register, as Tauri itself does", async () => {
    await expect(invoke("no_such_command")).rejects.toMatch(/no_such_command not found/);
  });

  it("refuses a wrong argument in the command's own generated wrapper", async () => {
    await expect(invoke("pty_stop", { session: 1 })).rejects.toMatch(/missing required key id/);
  });

  it("carries a channel's messages to the page in their order, those after the command returned too", async () => {
    const heard: Heard[] = [];
    const { page } = await connectDeck();
    await subscribeLifecycle((message) => heard.push(message));
    await host().until("the first snapshot", () => snapshots(heard).length > 0);
    expect(snapshots(heard)[0]?.snapshot.open).toBe(false);
    await bootHandshake(page, { workspaces: [workspace(host().work)] }, "loaded", STARTS);
    await host().until("the barrier down", () => snapshots(heard).some(({ snapshot }) => snapshot.open));
    const versions = snapshots(heard).map(({ version }) => version);
    expect(versions).toEqual([...versions].sort((a, b) => a - b));
    expect(new Set(versions).size).toBe(versions.length);
  });

  it("rejects delayed deck writes and facts after a page takes over the same machine", async () => {
    const a = await connectDeck();
    const deck = { workspaces: [workspace(host().work)] };
    await bootHandshake(a.page, deck, "loaded", { ...STARTS, seq: 80, deckRev: 80 });
    await saveDeckState("first", a.page, 80, []);
    const held = host().hold({ request: "deck_state_save" });
    const stale = saveDeckState("late", a.page, 81, []);
    await held.caught;
    const b = await connectDeck();
    expect(b.revision).toBe(80);
    expect(await loadDeckState(b.page)).toBe("first");
    held.release();
    await expect(stale).rejects.toBe("stalePage");
    await expect(quarantineDeckState(a.page)).rejects.toBe("stalePage");
    await expect(loadDeckState(a.page)).rejects.toBe("stalePage");
    const seen: Heard[] = [];
    await subscribeLifecycle(message => seen.push(message));
    await reportDeckSaved(a.page, 1024);
    await sendStartFacts(a.page, { ...STARTS, seq: 81, deckRev: 1024 });
    await sendStartFacts(b.page, { ...STARTS, seq: 81, deckRev: 81 });
    await host().until("the new page owns the acknowledgement", () =>
      snapshots(seen).some(({ snapshot }) => snapshot.starts?.page === b.page && snapshot.starts.seq === 81));
    expect(snapshots(seen).some(({ snapshot }) => snapshot.starts?.page === a.page && snapshot.starts.seq === 81)).toBe(false);
    await saveDeckState("second", b.page, 81, []);
    const c = await connectDeck();
    expect(c.revision).toBe(81);
    expect(await loadDeckState(c.page)).toBe("second");
  });

  it("holds a request, and the host's reply, until each is let go", async () => {
    const request = host().hold({ request: "app_info" });
    let answered = false;
    const asked = fetchAppInfo().then((info) => {
      answered = true;
      return info;
    });
    await request.caught;
    // Another question goes and comes back past the one held.
    expect(await pathsAreImages([])).toEqual([]);
    expect(answered).toBe(false);
    const reply = host().hold({ reply: "app_info" });
    request.release();
    await reply.caught;
    expect(answered).toBe(false);
    reply.release();
    expect(await asked).toMatchObject({ name: "KeepDeck" });
  });

  it("starts a real process on the machine's lease, and the page's registry hears it speak and end", async () => {
    const { page } = await connectDeck();
    await subscribeLifecycle(() => {});
    await bootHandshake(page, { workspaces: [workspace(host().work)] }, "loaded", STARTS);
    // A pane's process is let in by the machine's own start: a plugin's is
    // leased at the door.
    const owner = { kind: "plugin", plugin: "host-harness", workspace: "ws-1" } as const;
    const lease = await askLease({ kind: "launch", workspace: "ws-1", owner, dir: host().work });
    if (lease.kind !== "answered" || lease.answer.kind !== "leased") throw new Error(`no lease: ${JSON.stringify(lease)}`);
    const registry = createPtyManager(openSession);
    let spoke = false;
    registry.attach("pane-1", {
      onExit: () => {},
      onSpawnError: () => {},
      onReady: () => {},
      onLaunched: () => (spoke = true),
    });
    registry.acquire(
      "pane-1",
      { command: "/bin/sh", args: ["-c", "echo READY from a real process; exec sleep 30"], cwd: host().work, cols: 80, rows: 24, mode: "bytes" },
      { permit: lease.answer.permit, owner },
    );
    await host().until("the process is live and has spoken", () => registry.state("pane-1").kind === "live" && spoke);
    await registry.close("pane-1");
    expect(registry.state("pane-1").kind).toBe("none");
  });
});
