// @vitest-environment happy-dom
import { execFileSync } from "node:child_process";
import { writeFileSync } from "node:fs";
import { join } from "node:path";
import { act, useState, useSyncExternalStore } from "react";
import { createRoot } from "react-dom/client";
import { describe, expect, it } from "vitest";
import { readManifest, type KeepDeckPlugin } from "@keepdeck/plugin-api";
import { present } from "@keepdeck/plugin-api/testing";
import { installResizeObserver, pinListViewport } from "@keepdeck/ui-kit/virtualGeometry.test-support";
import filesManifest from "../plugins/files/manifest.json";
import files from "../plugins/files/src/index";
import gitManifest from "../plugins/git/manifest.json";
import git from "../plugins/git/src/index";
import { toWorkspaceSnapshot } from "../src/app/pluginSnapshots";
import { AppRuntimeProvider } from "../src/app/runtimeContext";
import { DockRegion } from "../src/components/dock/DockRegion";
import { PluginOverlays } from "../src/components/PluginOverlays";
import { startDeck, type Deck } from "../src/testing/host/deck";
import { answersTo, callsOf, useHost, type Host } from "../src/testing/host/host";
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
  const [selected, select] = useState("keepdeck.files:files");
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
          selectedPaneId: null, crashes: [], onOpenPreview() {},
        }}
        activeTab={selected}
        onSelectTab={select}
      />
      <PluginOverlays />
    </AppRuntimeProvider>
  );
}

function watches(h: Host, service: "fs" | "git", live: number) {
  const watch = `project_${service}_watch`;
  const unwatch = `project_${service}_unwatch`;
  const started = callsOf(h, watch);
  const stopped = callsOf(h, unwatch);
  expect(started.length).toBeGreaterThan(0);
  expect(answersTo(h, watch)).toHaveLength(started.length);
  expect(answersTo(h, unwatch)).toHaveLength(stopped.length);
  expect(started.length - stopped.length).toBe(live);
  for (const call of [...started, ...stopped]) expect(call).toMatchObject({ path: h.work });
  // The host fan-out keeps one event listener per service for the runtime.
  // Local subscriptions come and go without adding a listener each visit.
  const event = `deck://project-${service}/change`;
  expect(callsOf(h, "plugin:event|listen").filter((args) =>
    typeof args === "object" && args !== null && "event" in args && args.event === event,
  )).toHaveLength(1);
}

describe("Files and Git on the host", () => {
  const host = useHost();

  it("releases hidden watches twice and keeps only an open diff live across edits", async () => {
    const h = host();
    const d = await startDeck(h, {}, { plugins: [install("files", filesManifest, files), install("git", gitManifest, git)] });
    const mount = document.body.appendChild(document.createElement("main"));
    const root = createRoot(mount);
    installResizeObserver();
    const restoreTree = pinListViewport("files__scroll", 440, 340, 22);
    const restoreGit = pinListViewport("git__list", 480, 340, 24);
    try {
      const tracked = join(h.work, "tracked.unknown");
      writeFileSync(tracked, "original\n");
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
      run("add", "tracked.unknown");
      run("-c", "user.name=kd", "-c", "user.email=kd@localhost", "commit", "-qm", "tracked");
      const { paneId } = await d.agentUp();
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
      const live = (service: "fs" | "git") => {
        const watch = `project_${service}_watch`;
        const unwatch = `project_${service}_unwatch`;
        return served(watch) && served(unwatch) && callsOf(h, watch).length - callsOf(h, unwatch).length === 1;
      };
      const hidden = async () => {
        await click('[aria-label="Close tools"]');
        await until("the host has removed both watches", () => ["fs", "git"].every((service) =>
          answersTo(h, `project_${service}_unwatch`).length === callsOf(h, `project_${service}_watch`).length));
        watches(h, "fs", 0);
        watches(h, "git", 0);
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
      const trackedRow = () => mount.querySelector("#git-sec-changes")?.textContent?.includes("tracked.unknown") === true;
      await hover();
      await until("Files is live", () => !!mount.querySelector(".files__row") && live("fs"));
      watches(h, "fs", 1);
      expect(callsOf(h, "project_git_status")).toHaveLength(0);
      await click(".dock__tab", "Git");
      await until("Git is live", () => !!mount.querySelector(".git__sechdr") && live("git"));
      await click(".git__sechdr", "History");
      await until("the tracked commit is listed", () => !!mount.querySelector("#git-sec-history .git__row"));
      expect(trackedRow()).toBe(false);

      for (const cycle of [1, 2]) {
        await hidden();
        const mark = h.tape.length;
        writeFileSync(tracked, `changed-${cycle}\n`);
        const name = `new-${cycle}.unknown`;
        writeFileSync(join(h.work, name), "new\n");
        await report(20 + cycle);
        for (const command of ["project_fs_read_dir", "project_git_status", "project_git_history"]) {
          expect(callsOf(h, command, mark)).toHaveLength(0);
        }
        await hover();
        await until("the changed file and history returned", () =>
          trackedRow() && !!mount.querySelector("#git-sec-history .git__row"));
        await click(".dock__tab", "Files");
        await until("Files read the new listing", () => mount.textContent?.includes(name) === true && live("fs"));
        watches(h, "fs", 1);
        await click(".dock__tab", "Git");
        await until("the list recovered its subscription", () =>
          trackedRow() && served("project_fs_unwatch") && live("git") &&
          !!mount.querySelector("#git-sec-history .git__row"));
        await click("#git-sec-changes button.git__row", "tracked.unknown");
        await until("the diff opened", () => !!mount.querySelector(".peek")?.textContent?.includes(`changed-${cycle}`));
        await click('[aria-label="Close tools"]');
        watches(h, "fs", 0);
        watches(h, "git", 1);
        const diffMark = h.tape.length;
        await report(40 + cycle);
        expect(callsOf(h, "project_git_status", diffMark)).toHaveLength(0);
        writeFileSync(tracked, `reviewed-${cycle}\n`);
        await until("the detached diff followed the edit", () =>
          !!mount.querySelector(".peek")?.textContent?.includes(`reviewed-${cycle}`));
        expect(callsOf(h, "project_git_status", diffMark).length).toBeGreaterThan(0);
        expect(callsOf(h, "project_git_history", diffMark)).toHaveLength(0);
        expect(callsOf(h, "project_fs_read_dir", diffMark)).toHaveLength(0);
        await click(".peek");
        await until("the last subscriber released Git", () =>
          answersTo(h, "project_git_unwatch").length === callsOf(h, "project_git_watch").length);
        watches(h, "git", 0);
        if (cycle === 1) {
          await hover();
          await until("Git resumed", () => trackedRow() && !!mount.querySelector("#git-sec-history .git__row"));
        }
      }
    } finally {
      await act(async () => root.unmount());
      restoreGit();
      restoreTree();
      mount.remove();
      d.dispose();
    }
  });
});
