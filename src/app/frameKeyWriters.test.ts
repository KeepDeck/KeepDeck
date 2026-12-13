/**
 * The deck is written with the transitions that move the key of a team's
 * frame on the stage (FrameKeyAction) only by its two writers — the owner of
 * the lifecycle's commands and the stage's writer — through its one queue of
 * writes, so the frame of every deck is in before the deck is. A third
 * caller anywhere on the page is red here, named by its file and line; the
 * types hold the same line (DeckActions has none of them).
 */
import { readdirSync, readFileSync } from "node:fs";
import { join, relative } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";
import type { FrameKeyAction } from "./deckActions";

const SRC = fileURLToPath(new URL("../", import.meta.url));

/** Every transition that moves a frame's key — every one, by its type. */
const FRAME_KEY: Record<FrameKeyAction, true> = {
  addAgentPane: true,
  closeAgent: true,
  toggleFocus: true,
  toggleMinimize: true,
  restoreSuspendedPane: true,
  moveSuspendedToTray: true,
  joinTeam: true,
  dissolveTeam: true,
  openTeam: true,
  closeTeam: true,
  requestPanesWake: true,
};
const NAMES = Object.keys(FRAME_KEY).join("|");

/** The two writers: the only files that reach one of them. */
const WRITERS = ["app/lifecycle/deckCommands.ts", "app/stageActions.ts"];
/** Where a transition is made: the only files that spell its action. */
const MAKERS = (file: string) => file === "app/deckActions.ts" || file.startsWith("domain/deck/");

/** A reach for one of them — a call, or a function handed on — and the
 * identifier it is reached on. */
const REACH = new RegExp(`([\\w$]*)\\??\\.(${NAMES})\\b`, "g");
/** An action of one of them spelled out. */
const SPELLED = new RegExp(`type:\\s*["'](${NAMES})["']`, "g");
/** A receiver named as a constant — a table of words, a setting — holds
 * none of the deck's transitions: `WORKTREE_WORDS.openTeam` is a label. */
const CONSTANT = /^[A-Z][A-Z0-9_]*$/;

/** The page's own code: every .ts and .tsx under src/ but tests and what
 * only tests use. */
function production(dir: string): string[] {
  return readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
    const path = join(dir, entry.name);
    const file = relative(SRC, path).split("\\").join("/");
    if (entry.isDirectory()) return file === "testing" ? [] : production(path);
    if (!/\.tsx?$/.test(entry.name) || file === "app/testing.ts") return [];
    if (/\.test\.|\.test-support\.|testSupport|\.fake\./i.test(entry.name)) return [];
    return [file];
  });
}

/** Each line of `file` with a match of `pattern` that `counts`, as
 * `file:line: text`. */
function hits(file: string, pattern: RegExp, counts: (match: RegExpMatchArray) => boolean = () => true): string[] {
  return readFileSync(join(SRC, file), "utf8")
    .split("\n")
    .flatMap((line, at) => ([...line.matchAll(pattern)].some(counts) ? [`${file}:${at + 1}: ${line.trim()}`] : []));
}

const reaches = (file: string) => hits(file, REACH, (match) => !CONSTANT.test(match[1]));
const spells = (file: string) => hits(file, SPELLED);

describe("the transitions that move a frame's key", () => {
  const files = production(SRC);

  it("are reached only by the deck's two writers", () => {
    expect(files.length).toBeGreaterThan(0);
    // Read the way the rule is held: each writer reaches them.
    for (const writer of WRITERS) expect(reaches(writer), writer).not.toEqual([]);
    const others = files.filter((file) => !WRITERS.includes(file)).flatMap(reaches);
    expect(others, `only ${WRITERS.join(" and ")} may reach these — write through them:\n${others.join("\n")}`).toEqual([]);
  });

  it("are spelled as actions only where the deck's transitions are made", () => {
    expect(spells("app/deckActions.ts")).not.toEqual([]);
    const others = files.filter((file) => !MAKERS(file)).flatMap(spells);
    expect(others, `only the deck's actions and its domain may spell these:\n${others.join("\n")}`).toEqual([]);
  });
});
