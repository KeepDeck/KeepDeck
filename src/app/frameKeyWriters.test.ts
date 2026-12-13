/**
 * The deck is written with the transitions that move the key of a team's
 * frame on the stage (FrameKeyAction) only by its two writers — the owner of
 * the lifecycle's commands and the stage's writer — through its one queue of
 * writes, so the frame of every deck is in before the deck is. A third
 * caller anywhere on the page is red here, named by its file and line; the
 * types hold the same line (DeckActions has none of them). The full set of
 * transitions is reached only through the queue — a draft's — and the queue
 * only by the two writers and the runtime that builds it: a third caller
 * that unpacks one from the full set, which no `.name` shows, is red too.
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
/** Where the full set of transitions is made, and the queue whose drafts
 * are the only ones handed it. */
const FULL_SET = ["app/deckActions.ts", "app/deckWrites.ts"];
/** Who reaches the queue: its two writers, and the runtime that builds it. */
const QUEUE_HOLDERS = [...WRITERS, "app/runtime.ts"];
/** Where a transition is made: the only files that spell its action. */
const MAKERS = (file: string) => file === "app/deckActions.ts" || file.startsWith("domain/deck/");

/** A reach for one of them — a call, or a function handed on, by its name
 * or by its key in brackets — and the identifier it is reached on (the
 * first group, or the third for brackets). */
const REACH = new RegExp(
  `([\\w$]*)\\??\\.(${NAMES})\\b|([\\w$\\])]+)(?:\\?\\.)?\\[\\s*["'\`](${NAMES})["'\`]\\s*\\]`,
  "g",
);
/** The full set of transitions made. */
const FULL = /\bdraftActions\(/g;
/** The queue reached: its module imported. */
const QUEUE = /from\s+["'](?:\.{1,2}\/)+(?:app\/)?deckWrites(?:\.[jt]s)?["']/g;
/** An action of one of them spelled out. */
const SPELLED = new RegExp(`type:\\s*["'\`](${NAMES})["'\`]`, "g");
/** A receiver named as a constant — a table of words, a setting — holds
 * none of the deck's transitions: `WORKTREE_WORDS.openTeam` is a label. */
const CONSTANT = /^[A-Z][A-Z0-9_]*$/;
/** Reaches, by file, that are not the deck's though they share a
 * transition's name: the receiver, the interface its members are declared
 * in, and the names it shares. The native menu's callbacks (`MenuActions`)
 * are named after its items, and "Close Agent" is one. Any other name on
 * that receiver, and any other receiver in the file, is still read. */
const NOT_THE_DECK: Readonly<Record<string, { receiver: string; declared: string; names: readonly FrameKeyAction[] }>> = {
  "app/useMenuHotkeys.ts": { receiver: "actions", declared: "MenuActions", names: ["closeAgent"] },
};

/** The page's own code: every .ts, .tsx, .js and .jsx under src/ but tests and what
 * only tests use. */
function production(dir: string): string[] {
  return readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
    const path = join(dir, entry.name);
    const file = relative(SRC, path).split("\\").join("/");
    if (entry.isDirectory()) return file === "testing" ? [] : production(path);
    if (!/\.[jt]sx?$/.test(entry.name) || file === "app/testing.ts") return [];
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

/** The members `name` declares in `file`, by their names. */
function membersOf(file: string, name: string): string[] {
  const source = readFileSync(join(SRC, file), "utf8");
  const body = new RegExp(`interface\\s+${name}\\s*\\{([^}]*)\\}`).exec(source)?.[1] ?? "";
  return [...body.matchAll(/^\s*([\w$]+)\s*[(:?]/gm)].map((member) => member[1]);
}

const reaches = (file: string) =>
  hits(file, REACH, (match) => {
    const receiver = match[1] ?? match[3] ?? "";
    const name = match[2] ?? match[4];
    const apart = NOT_THE_DECK[file];
    const notTheDeck = apart?.receiver === receiver && (apart.names as readonly string[]).includes(name);
    return !CONSTANT.test(receiver) && !notTheDeck;
  });
const spells = (file: string) => hits(file, SPELLED);
const full = (file: string) => hits(file, FULL);
const queued = (file: string) => hits(file, QUEUE);

describe("the transitions that move a frame's key", () => {
  const files = production(SRC);

  it("are reached only by the deck's two writers", () => {
    expect(files.length).toBeGreaterThan(0);
    // Read the way the rule is held: each writer reaches them.
    for (const writer of WRITERS) expect(reaches(writer), writer).not.toEqual([]);
    const others = files.filter((file) => !WRITERS.includes(file)).flatMap(reaches);
    expect(others, `only ${WRITERS.join(" and ")} may reach these — write through them:\n${others.join("\n")}`).toEqual([]);
  });

  it("are passed over only where the reach is to a member of another interface of that name", () => {
    for (const [file, apart] of Object.entries(NOT_THE_DECK)) {
      const declared = membersOf(file, apart.declared);
      expect(declared, `${file} declares ${apart.declared}`).not.toEqual([]);
      for (const name of apart.names) expect(declared, `${file}: ${apart.declared}.${name}`).toContain(name);
    }
  });

  it("are reached in full only on a draft of the deck's one queue, and the queue only by its two writers", () => {
    expect(full("app/deckWrites.ts")).not.toEqual([]);
    const making = files.filter((file) => !FULL_SET.includes(file)).flatMap(full);
    expect(making, `only the deck's queue may make the full set of its transitions:\n${making.join("\n")}`).toEqual([]);
    for (const holder of QUEUE_HOLDERS) expect(queued(holder), holder).not.toEqual([]);
    const reaching = files.filter((file) => !QUEUE_HOLDERS.includes(file)).flatMap(queued);
    expect(reaching, `only ${QUEUE_HOLDERS.join(", ")} may reach the deck's queue:\n${reaching.join("\n")}`).toEqual([]);
  });

  it("are spelled as actions only where the deck's transitions are made", () => {
    expect(spells("app/deckActions.ts")).not.toEqual([]);
    const others = files.filter((file) => !MAKERS(file)).flatMap(spells);
    expect(others, `only the deck's actions and its domain may spell these:\n${others.join("\n")}`).toEqual([]);
  });
});
