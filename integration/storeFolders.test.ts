import { chmodSync, mkdirSync, mkdtempSync, readdirSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import type { FsEntry } from "@keepdeck/plugin-api";
import { claudeUsageProof } from "../plugins/claude/src/usageProof";
import { findRolloutById, locateRollout } from "../plugins/codex/src/store";

/**
 * What the agents' plugins say of a session's file they look for, on real
 * folders. "Not there" ends the search for good, so it is said only where
 * every folder was looked in.
 */
let home = "";
let closed: string[] = [];
const at = (path: string) => join(home, path);

/** As the host lists a folder: a link is told as a link. */
const readDir = async (path: string): Promise<FsEntry[]> => {
  const folder = path.replace(/^~/, home);
  return readdirSync(folder, { withFileTypes: true }).map((entry) => ({
    name: entry.name,
    path: join(folder, entry.name),
    kind: entry.isSymbolicLink() ? "symlink" : entry.isDirectory() ? "dir" : "file",
  }));
};

const write = (path: string) => {
  mkdirSync(dirname(at(path)), { recursive: true });
  writeFileSync(at(path), "");
};
const close = (path: string) => {
  chmodSync(at(path), 0o000);
  closed.push(at(path));
};

beforeEach(() => {
  home = mkdtempSync(join(tmpdir(), "kd-stores-"));
});
afterEach(() => {
  for (const folder of closed) chmodSync(folder, 0o700);
  closed = [];
  rmSync(home, { recursive: true, force: true });
});

describe("a codex session looked for by its id", () => {
  const ID = "019f7700-0000-7000-8000-000000000003";
  const OTHER = "019f7700-0000-7000-8000-000000000001";
  const ARCHIVED = "019f7700-0000-7000-8000-000000000002";
  const [NEW_DAY, OLD_DAY, ARCHIVE] = [".codex/sessions/2026/07/18", ".codex/sessions/2026/07/17", ".codex/archived_sessions"];
  const name = (id: string) => `rollout-2026-07-17T03-00-00-${id}.jsonl`;
  const ctx = { services: { fs: { readDir } } };

  it("is not there where every folder was looked in, with an archive or without one", async () => {
    write(`${NEW_DAY}/${name(OTHER)}`);
    expect(await locateRollout(ctx, ID)).toBeNull();
    write(`${ARCHIVE}/${name(ID)}`);
    expect(await locateRollout(ctx, ID)).toBe(at(`${ARCHIVE}/${name(ID)}`));
  });

  it.each([
    [NEW_DAY, ID],
    [".codex/sessions", ID],
    [`${ARCHIVE}/2026`, ARCHIVED],
  ])("is not said to be missing while %s cannot be listed", async (folder, id) => {
    write(`${NEW_DAY}/${name(ID)}`);
    write(`${OLD_DAY}/${name(OTHER)}`);
    write(`${ARCHIVE}/2026/${name(ARCHIVED)}`);
    close(folder);
    await expect(locateRollout(ctx, id)).rejects.toThrow("not looked in");
    expect(await findRolloutById(ctx, id), "the history goes on without it").toBeNull();
  });

  it("is found although another folder cannot be listed", async () => {
    write(`${NEW_DAY}/${name(ID)}`);
    write(`${OLD_DAY}/${name(OTHER)}`);
    close(NEW_DAY);
    expect(await locateRollout(ctx, OTHER)).toBe(at(`${OLD_DAY}/${name(OTHER)}`));
  });
});

describe("claude's sessions", () => {
  const PROJECTS = ".claude/projects";
  const files = async () => {
    const { bySession, complete } = await claudeUsageProof({ readDir }).files();
    return { found: Object.fromEntries(bySession), complete };
  };

  it("are found through links to a folder and to a file as well", async () => {
    write("elsewhere/project/linked.jsonl");
    write("elsewhere/one.jsonl");
    write(`${PROJECTS}/own/s.jsonl`);
    symlinkSync(at("elsewhere/project"), at(`${PROJECTS}/away`));
    symlinkSync(at("elsewhere/one.jsonl"), at(`${PROJECTS}/own/one.jsonl`));
    const found = { linked: [at(`${PROJECTS}/away/linked.jsonl`)], one: [at(`${PROJECTS}/own/one.jsonl`)], s: [at(`${PROJECTS}/own/s.jsonl`)] };
    expect(await files()).toEqual({ found, complete: true });
    close("elsewhere/project");
    expect(await files()).toEqual({ found: { one: found.one, s: found.s }, complete: false });
  });

  it("are not all known while a link leads nowhere", async () => {
    write(`${PROJECTS}/own/s.jsonl`);
    symlinkSync(at("gone"), at(`${PROJECTS}/away`));
    expect(await files()).toEqual({ found: { s: [at(`${PROJECTS}/own/s.jsonl`)] }, complete: false });
  });
});
