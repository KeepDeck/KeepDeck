// @vitest-environment happy-dom
import { execFileSync } from "node:child_process";
import { writeFileSync } from "node:fs";
import { join } from "node:path";
import { act, useState, useSyncExternalStore } from "react";
import { createRoot } from "react-dom/client";
import { describe, expect, it } from "vitest";
import { readManifest, type GitOperations, type KeepDeckPlugin } from "@keepdeck/plugin-api";
import { present } from "@keepdeck/plugin-api/testing";
import { installResizeObserver, pinListViewport } from "@keepdeck/ui-kit/virtualGeometry.test-support";
import filesManifest from "../plugins/files/manifest.json";
import files from "../plugins/files/src/index";
import gitManifest from "../plugins/git/manifest.json";
import git from "../plugins/git/src/index";
import { toWorkspaceSnapshot } from "../src/app/pluginSnapshots";
import { AppRuntimeProvider } from "../src/app/runtimeContext";
import { DockRegion } from "../src/components/dock/DockRegion";
import { gitOperations } from "../src/ipc/gitOperations";
import { startDeck, type Deck } from "../src/testing/host/deck";
import { answersTo, callsOf, repliedTo, settledCalls, useHost, type Host, type TapeLine } from "../src/testing/host/host";
import { pointerEvent } from "../src/ui/dragManager.test-support";

function install(source: string, raw: unknown, plugin: KeepDeckPlugin) {
  const parsed = readManifest(raw);
  if (!parsed.ok) throw new Error(parsed.errors.join(", "));
  return { source, manifest: parsed.manifest, load: async () => plugin };
}

// The mock webview has no native pointer. Only DOM events report its location.
const windowPointer = { pointerInWindow: async () => null, pointerOnWindow: async () => null };

function Tools({ deck }: { deck: Deck }) {
  const { plugins, paneUsage } = deck.runtime;
  // A real agent report renders the page again, including its workspace facts.
  useSyncExternalStore(paneUsage.subscribe, paneUsage.getSnapshot);
  const store = deck.runtime.deckStore;
  const { viewByWs } = useSyncExternalStore(store.subscribe, store.getSnapshot);
  const wsId = deck.workspace().id;
  const [pinned, pin] = useState(false);
  return (
    <AppRuntimeProvider runtime={{ ...deck.runtime, windowPointer }}>
      <DockRegion
        control={{ pinned, togglePin: () => pin(!pinned) }}
        blocked={false}
        onDisplay={() => {}}
        tabs={{
          owner: plugins.pluginViews, contributions: plugins.pluginRegistries.views.list(),
          instance: deck.workspace().instance, snapshot: () => toWorkspaceSnapshot(deck.workspace()),
          selectedPaneId: null, openTeamId: null, crashes: [], onOpenPreview() {},
        }}
        activeTab={viewByWs[wsId]?.dockTab ?? "keepdeck.files:files"}
        onSelectTab={tabId => store.dispatch({ type: "setDockTab", wsId, tabId })}
      />
    </AppRuntimeProvider>
  );
}

// Joining or rechecking a subscriber doesn't create another OS watch.
function fileStarts(h: Host) {
  return callsOf(h, "project_fs_watch").filter((args) =>
    !(typeof args === "object" && args !== null && "join" in args && args.join === true),
  ).length;
}

function fileWatches(h: Host, live: number) {
  const watch = "project_fs_watch";
  const unwatch = "project_fs_unwatch";
  const started = callsOf(h, watch);
  const stopped = callsOf(h, unwatch);
  expect(started.length).toBeGreaterThan(0);
  expect(answersTo(h, watch)).toHaveLength(started.length);
  expect(answersTo(h, unwatch)).toHaveLength(stopped.length);
  expect(fileStarts(h) - stopped.length).toBe(live);
  for (const call of [...started, ...stopped]) expect(call).toMatchObject({ path: h.work });
  // The host fan-out keeps one event listener per service for the runtime.
  // Local subscriptions come and go without adding a listener each visit.
  const event = "deck://project-fs/change";
  expect(callsOf(h, "plugin:event|listen").filter((args) =>
    typeof args === "object" && args !== null && "event" in args && args.event === event,
  )).toHaveLength(1);
}

// A change can reach the waiting client just before revoke. Otherwise
// revoke cancels both the wait and any snapshot still in flight.
function gitReadsFinished(h: Pick<Host, "tape">) {
  const waits = settledCalls(h, "git_operations_wait");
  const snapshots = settledCalls(h, "git_operations_snapshot");
  return waits.length === callsOf(h, "git_operations_wait").length &&
    waits.every(reply => "error" in reply ? reply.error === "revoked" : reply.ok === "changed") &&
    snapshots.length === callsOf(h, "git_operations_snapshot").length &&
    snapshots.every(reply => "ok" in reply || reply.error === "revoked");
}

it("requires every Git read to finish normally or by revocation before declaring the dock idle", () => {
  function finished(wait: object, snapshot?: object) {
    const tape: TapeLine[] = [
      { ms: 0, way: "page →", line: '{"id":1,"cmd":"git_operations_wait"}' },
      { ms: 1, way: "page →", line: '{"id":2,"cmd":"git_operations_snapshot"}' },
      { ms: 2, way: "← host", line: JSON.stringify({ ...wait, id: 1 }) },
    ];
    if (snapshot) tape.push({ ms: 3, way: "← host", line: JSON.stringify({ id: 2, ...snapshot }) });
    return gitReadsFinished({ tape });
  }
  const revoked = { error: "revoked" };
  const changed = { ok: "changed" };
  expect(finished(revoked)).toBe(false);
  expect(finished(revoked, { ok: {} })).toBe(true);
  expect(finished(changed, revoked)).toBe(true);
  expect(finished(changed, { error: "unavailable" })).toBe(false);
  expect(finished({ error: "busy" }, revoked)).toBe(false);
  expect(finished({ ok: "lost" }, revoked)).toBe(false);
});

describe("Files and Git on the host", () => {
  const host = useHost();

  it("revokes a built-in's native Git reads on restart with no dock view mounted", async () => {
    const h = host();
    const activations: GitOperations[] = [];
    const probe: KeepDeckPlugin = {
      activate(ctx) {
        activations.push(present(ctx.services.gitOperations, "built-in Git service"));
      },
    };
    const d = await startDeck(h, {}, { plugins: [install("git", gitManifest, probe)] });
    try {
      d.gitRepo();
      const workspace = await d.workspaceUp();
      const old = present(activations[0], "first activation");
      const found = await old.discover(workspace);
      if (!found.ok) throw new Error(found.error);
      const { scope } = found.value;
      const held = h.hold({ reply: "git_operations_snapshot" });
      const read = old.snapshot(scope);
      try {
        await held.caught;
        expect(answersTo(h, "git_operations_snapshot")).toHaveLength(1);
        await d.runtime.plugins.pluginHost.restart(gitManifest.id);
        await h.until("native Git owner released", () => answersTo(h, "git_operations_revoke").length === 1);
      } finally {
        held.release();
      }
      const revoked = { ok: false, error: "revoked" };
      expect(await read).toEqual(revoked);
      expect(await old.discover(workspace)).toEqual(revoked);
      // A replacement bind would itself retire the preceding owner.
      const owners = answersTo(h, "git_operations_bind");
      if (owners.length !== 1 || typeof owners[0] !== "string") throw new Error("Expected just the original binding");
      await expect(gitOperations.snapshot(owners[0], scope)).rejects.toEqual("revoked");
      const fresh = present(activations[1], "replacement activation");
      expect(await fresh.snapshot(scope)).toEqual(revoked);
      writeFileSync(join(h.work, "new.txt"), "after restart\n");
      const current = await fresh.discover(workspace);
      if (!current.ok) throw new Error(current.error);
      expect(await fresh.snapshot(current.value.scope)).toMatchObject({
        ok: true, value: { changes: expect.arrayContaining([expect.objectContaining({ path: "new.txt" })]) },
      });
      expect(callsOf(h, "git_operations_bind")).toHaveLength(2);
      expect(callsOf(h, "git_operations_snapshot")).toHaveLength(3);
      expect(callsOf(h, "pty_open")).toHaveLength(0);
    } finally {
      d.dispose();
    }
  });

  it("loads Git on demand, follows edits in the dock and releases even an open comparison when hidden", async () => {
    const h = host();
    const open = () => startDeck(h, {}, { plugins: [install("files", filesManifest, files), install("git", gitManifest, git)] });
    let d = await open();
    const mount = document.body.appendChild(document.createElement("main"));
    const root = createRoot(mount);
    installResizeObserver();
    const restoreTree = pinListViewport("files__scroll", 440, 340, 22);
    const restoreGit = pinListViewport("kdg-working", 280, 340, 28);
    const restoreGraph = pinListViewport("kdg-commits", 204, 340, 34);
    const restoreDiff = pinListViewport("kdg-comparison-scroll", 300, 340, 20);
    try {
      const tracked = join(h.work, "tracked.unknown");
      const earlier = join(h.work, "earlier.unknown");
      writeFileSync(tracked, "original\n");
      writeFileSync(earlier, "other file\n");
      const run = (...args: string[]) => execFileSync("git", args, {
        cwd: h.work,
        env: {
          PATH: process.env.PATH,
          HOME: h.home,
          GIT_CONFIG_GLOBAL: join(h.home, ".gitconfig"),
          GIT_CONFIG_SYSTEM: join(h.home, "gitconfig-system"),
          GIT_CONFIG_NOSYSTEM: "1",
        },
        stdio: "pipe",
      });
      run("init", "-q", "-b", "main");
      run("add", "tracked.unknown", "earlier.unknown");
      run("-c", "user.name=kd", "-c", "user.email=kd@localhost", "commit", "-qm", "tracked");
      const { paneId } = await d.agentUp();
      await h.until("the deck is saved", d.settled);
      // A fresh profile opts into deck tools through the same switch as Settings.
      const { pluginHost } = d.runtime.plugins;
      for (const id of [filesManifest.id, gitManifest.id]) {
        await pluginHost.setEnabled(id, true);
        expect(pluginHost.getInstalled().find((plugin) => plugin.manifest.id === id)?.status).toMatchObject({
          kind: "active",
        });
      }
      await act(async () => root.render(<Tools deck={d} />));

      const get = (selector: string) => present(mount.querySelector<HTMLElement>(selector), selector);
      const click = (selector: string, word = "") => act(async () => {
        present([...mount.querySelectorAll<HTMLElement>(selector)].find((node) =>
          node.textContent?.includes(word)), selector + word).click();
      });
      // Keep React in act while the host, a dwell timer or a list measurement
      // can answer. End each frame by flushing its React work before testing the DOM.
      const until = async (label: string, check: () => boolean) => {
        const start = performance.now();
        while (!check()) {
          if (performance.now() - start > 5000) throw new Error(`never: ${label}`);
          await act(async () => {
            await new Promise<number>((resolve) => window.requestAnimationFrame(resolve));
          });
        }
      };
      const served = (command: string) => answersTo(h, command).length === callsOf(h, command).length;
      const filesLive = () => served("project_fs_watch") && served("project_fs_unwatch")
        && fileStarts(h) - callsOf(h, "project_fs_unwatch").length === 1;
      // Releasing a scope rejects its pending wait. Count replies of both kinds.
      const pendingWaits = () => callsOf(h, "git_operations_wait").length - repliedTo(h, "git_operations_wait").length;
      const gitOwners = () => callsOf(h, "git_operations_bind").length - answersTo(h, "git_operations_revoke").length;
      const gitLive = () => gitOwners() === 1 && pendingWaits() === 1;
      const gitReleased = () => gitOwners() === 0 && gitReadsFinished(h);
      const gitRequests = (mark = 0) => h.tape.slice(mark).filter(({ way, line }) =>
        way === "page →" && line.includes('"cmd":"git_operations_'));
      const hidden = async () => {
        await click('[aria-label="Close tools"]');
        await until("the host has released Files and Git", () => gitReleased()
          && answersTo(h, "project_fs_unwatch").length === fileStarts(h));
        fileWatches(h, 0);
        expect(callsOf(h, "git_operations_revoke")).toEqual(answersTo(h, "git_operations_bind").map(owner => ({ owner })));
        expect(mount.querySelector(".kdg-preview")).toBeNull();
      };
      const hover = async () => {
        await act(async () => {
          document.body.dispatchEvent(pointerEvent("pointermove"));
          get(".dock-edge").dispatchEvent(pointerEvent("pointermove"));
        });
        await until("the hover opened Tools", () => !!mount.querySelector('.dock[data-open="true"]'));
      };
      const report = async (usedPct: number) => {
        await act(async () => {
          expect(await d.report(paneId, { type: "usage.report", payload: { usedPct } })).toBe(204);
        });
        expect(d.runtime.paneUsage.getSnapshot().panes.get(paneId)?.context?.usedPct).toBe(usedPct);
      };
      const trackedRow = () => mount.querySelector('.kdg-path[title="tracked.unknown"]')?.closest("button");
      const history = () => mount.querySelector(".kdg-commit .kdg-subject")?.textContent === "tracked";
      const preview = () => mount.querySelector(".kdg-preview");
      const shows = (text: string) => preview()?.querySelector(".kd-diff")?.textContent?.includes(text) === true;
      const openLocal = async (text: string) => {
        await click('.kdg-change[data-group="unstaged"]', "tracked.unknown");
        await until("the working tree comparison opened", () => shows(text) && shows("original"));
      };
      await hover();
      await until("Files is live", () => !!mount.querySelector(".files__row") && filesLive());
      fileWatches(h, 1);
      expect(gitRequests()).toHaveLength(0);
      await click(".dock__tab", "Git");
      await until("Git is live with the root commit", () => gitLive() && history());
      expect(trackedRow()).toBeUndefined();
      await click(".kdg-commit", "tracked");
      await until("the root commit files arrived", () => !!trackedRow());
      const committed = trackedRow();
      await click(".kdg-detail .kdg-change", "tracked.unknown");
      await until("the original file opened", () => shows("original"));
      await click('[aria-label="Close diff"]');
      expect(document.activeElement).toBe(committed);
      await click(".kdg-wip");

      for (const cycle of [1, 2]) {
        await hidden();
        const mark = h.tape.length;
        writeFileSync(tracked, `draft-${cycle}\n`);
        const name = `new-${cycle}.unknown`;
        writeFileSync(join(h.work, name), "new\n");
        await report(20 + cycle);
        expect(callsOf(h, "project_fs_read_dir", mark)).toHaveLength(0);
        expect(gitRequests(mark)).toHaveLength(0);
        await hover();
        await until("the changed file and history returned", () => !!trackedRow() && history() && gitLive());
        await click(".dock__tab", "Files");
        await until("Files read the new listing and Git stopped", () =>
          mount.textContent?.includes(name) === true && filesLive() && gitReleased());
        fileWatches(h, 1);
        await click(".dock__tab", "Git");
        await until("the list recovered its subscription", () =>
          !!trackedRow() && served("project_fs_unwatch") && gitLive() && history());
        await openLocal(`draft-${cycle}`);
        fileWatches(h, 0);
        const diffMark = h.tape.length;
        await report(40 + cycle);
        expect(callsOf(h, "git_operations_snapshot", diffMark)).toHaveLength(0);
        // Move the open file to another status index without changing its path.
        if (cycle === 1) writeFileSync(earlier, "another change\n");
        writeFileSync(tracked, `changed-${cycle}\n`);
        await until("the open comparison followed the edit", () => gitLive() && shows(`changed-${cycle}`));
        expect(shows(`draft-${cycle}`)).toBe(false);
        expect(answersTo(h, "git_operations_snapshot", diffMark).length).toBeGreaterThan(0);
        expect(callsOf(h, "git_operations_graph", diffMark)).toHaveLength(0);
        expect(callsOf(h, "project_fs_read_dir", diffMark)).toHaveLength(0);
        await click('[aria-label="Close diff"]');
        expect(document.activeElement).toBe(trackedRow());
        // Hide a live comparison on the next pass as well as a plain list.
        if (cycle === 1) await openLocal(`changed-${cycle}`);
      }
      await hidden();

      // Reload the page, keeping the native host, repo and lifecycle alive.
      await act(async () => root.render(null));
      const first = d.workspace();
      await d.deckSaved();
      d.dispose();
      const mark = h.tape.length;
      d = await open();
      await h.until("the workspace is restored", () => d.runtime.deckStore.getSnapshot().activeId === first.id);
      expect(d.workspace().instance).not.toBe(first.instance);
      await act(async () => root.render(<Tools deck={d} />));
      await hover();
      await until("Git reopened for the new workspace instance", () => history() && !!trackedRow());
      expect(callsOf(h, "git_operations_discover", mark)).toContainEqual(expect.objectContaining({
        target: expect.objectContaining({ workspace: first.id, instance: d.workspace().instance }),
      }));
      expect(callsOf(h, "pty_open", mark)).toHaveLength(0);

      // The hook can outlive its view. Hold only the reply to a real native
      // write, then change the working file while the dock has no owner.
      const command = "git_operations_decide_index";
      const held = h.hold({ reply: command });
      const stage = get('[aria-label="Stage tracked.unknown"]');
      const gesture = () => {
        const event = new MouseEvent("click", { bubbles: true });
        Object.defineProperty(event, "isTrusted", { value: true });
        stage.dispatchEvent(event);
      };
      try {
        await act(async () => { gesture(); });
        await until("the host applied Stage", () => answersTo(h, command).length === 1);
        await held.caught;
        expect(answersTo(h, command)).toEqual(["applied"]);
        expect(run("show", ":tracked.unknown").toString()).toBe("changed-2\n");
        await hidden();
        writeFileSync(tracked, "later edit\n");
      } finally {
        await act(async () => { held.release(); });
      }
      const reopen = h.tape.length;
      await hover();
      await until("the staged and later edits returned", () => gitLive() &&
        !!mount.querySelector('[aria-label="Unstage tracked.unknown"]') &&
        !!mount.querySelector('[aria-label="Stage tracked.unknown"]'));
      const [decision] = callsOf(h, command);
      if (!decision || typeof decision !== "object" || !("id" in decision) || typeof decision.id !== "string") {
        throw new Error("Missing Git decision identifier");
      }
      expect(decision).toMatchObject({ decision: "apply" });
      expect(answersTo(h, "git_operations_discover", reopen)).toContainEqual(expect.objectContaining({
        recovery: expect.objectContaining({ kind: "receipt", action: "stage", status: "applied",
          id: decision.id }),
      }));
      expect(callsOf(h, command)).toHaveLength(1);
      expect(run("show", ":tracked.unknown").toString()).toBe("changed-2\n");
      expect(run("show", ":earlier.unknown").toString()).toBe("other file\n");
    } finally {
      await act(async () => root.unmount());
      restoreDiff();
      restoreGraph();
      restoreGit();
      restoreTree();
      mount.remove();
      d.dispose();
    }
  });
});
