import { existsSync, mkdirSync, writeFileSync } from "node:fs";
import { unlink, writeFile } from "node:fs/promises";
import { join } from "node:path";
import type { PluginSessions, SharedClientPlan } from "@keepdeck/plugin-api";
import { expect, vi } from "vitest";
import { runOpencode } from "../plugins/opencode-common/src/exec";
import { forkInto, type ForkPorts } from "../plugins/opencode-common/src/fork";
import { recipeV2 } from "../plugins/opencode-common/src/forkRecipe";
import { forkService } from "../plugins/opencode-common/src/forkService.test-support";

// Disposable profile. Every command uses the same service as the real PTY.
// The test controls only the timing of the host's cancellation and retirement.
export async function seedFork(
  client: "opencode" | "opencode-native", target: string, sessions: Pick<PluginSessions, "spawn">,
  launcher: string, service: SharedClientPlan["service"],
) {
  const source = join(target, client + " source directory");
  const scratch = join(source, "scratch.json");
  const seed = join(source, "seed.json");
  const sessionId = "ses_0db9e24cbffej1WlbsRKynAHf3";
  mkdirSync(source);
  writeFileSync(seed, JSON.stringify({
    info: {
      id: sessionId, title: "Synthetic fork", location: { directory: source },
      projectID: "global", cost: 0, time: { created: 1, updated: 1 },
      tokens: { input: 0, output: 0, reasoning: 0, cache: { read: 0, write: 0 } },
    },
    messages: [{
      id: "msg_f2461db4d001rzij8gRRPwcFG1", time: { created: 1 }, text: "Synthetic content", type: "user",
    }, {
      id: "msg_f2461db59001yU4L8wO2GP6bj9", time: { created: 2, completed: 3 },
      type: "assistant", agent: "build", model: { id: "synthetic", providerID: "synthetic" },
      content: [{ type: "text", text: "Synthetic answer" }],
      finish: "stop", rawFinish: "stop", cost: 0,
      tokens: { input: 0, output: 0, reasoning: 0, cache: { read: 0, write: 0 } },
    }],
  }));
  const imports: string[] = [];
  const handoff = service.handoff;
  if (!handoff) throw new Error("Missing operation");
  const recipe = { ...forkService, handoff };
  let loseReply = false;
  const ports: ForkPorts = {
    client, service: recipe,
    log: { warn: () => {} },
    services: {
      fs: { readDir: async () => [] },
      fsWrite: {
        writeFile: (_path, text) => writeFile(scratch, text),
        remove: () => unlink(scratch),
      },
      sessions: {
        spawn(opts, emit) {
          expect(opts.command).toBe("opencode");
          expect(opts.service).toEqual(recipe);
          const args = (opts.args ?? []).map((arg) =>
            arg.startsWith("/tmp/keepdeck-opencode/") ? scratch : arg);
          if (args[1] === "import") imports.push(args[2]);
          const lost = loseReply && args[1] === "import";
          return sessions.spawn({ ...opts, command: "node", args: [launcher, ...args], service }, (event) => {
            if (!lost || event.type === "exit") emit(event);
          });
        },
      },
    },
  };
  const seeded = await runOpencode(ports, recipeV2.importArgs(seed, source), source);
  expect(recipeV2.readImport(seeded, sessionId)).toEqual({ kind: "imported" });
  const request = { paneId: "pane-1", cwd: target, sessionId, missing: "missing seed" };
  const read = async (id: string) => recipeV2.readExport(await runOpencode(ports, recipeV2.exportArgs(id), target));
  const checkSource = async () => expect(await read(sessionId)).toMatchObject({
    kind: "document", document: { info: { id: sessionId, location: { directory: source } }, messages: [{ text: "Synthetic content" }, { content: [{ text: "Synthetic answer" }] }] },
  });
  async function copy(cancelled: () => boolean) {
    const onRollback = vi.fn<(undo: (unbound: () => boolean) => Promise<void>) => void>();
    const id = await forkInto(ports, recipeV2, { ...request, preparation: { handoff: recipe.handoff, cancelled, onRollback } });
    expect(id).not.toBe(sessionId);
    expect(existsSync(scratch)).toBe(false);
    expect(onRollback).toHaveBeenCalledOnce();
    return { id, rollback: onRollback.mock.calls[0][0] };
  }
  return {
    async cancel(beforeRollback?: (id: string) => Promise<void>) {
      await expect(copy(() => existsSync(scratch))).rejects.toThrow("cancelled");
      expect(existsSync(scratch)).toBe(false);
      expect(imports).toEqual([seed]);
      const { id, rollback } = await copy(() => false);
      expect((await read(id)).kind).toBe("document");
      await beforeRollback?.(id);
      await rollback(() => true);
      expect((await read(id)).kind).toBe("missing");
      expect(imports).toEqual([seed, scratch]);
      await checkSource();
    },
    async keep() {
      // Commit the import but lose its stdout. Only read-back can establish
      // ownership now. A second import, even an unsuccessful one, is a bug.
      const before = imports.length;
      loseReply = true;
      const { id } = await copy(() => false);
      expect(imports.length).toBe(before + 1);
      expect(await read(id)).toMatchObject({
        kind: "document", document: { info: { id, location: { directory: target } } },
      });
      await checkSource();
      return id;
    },
  };
}
