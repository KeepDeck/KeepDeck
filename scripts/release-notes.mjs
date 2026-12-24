#!/usr/bin/env node
// Composes the rolling release's notes: the install one-liner plus a
// changelog — the title of every pull request merged since the previously
// RELEASED version's tag. Titles say what the user gets, by repo convention,
// so they are the changelog. Zero dependencies; CI runs it when it publishes,
// from a full (fetch-depth: 0) checkout, and it works locally the same way.
//
//   node scripts/release-notes.mjs --version 2026.12.25 --previous 2026.12.24 \
//     --repo owner/name --out notes.md
//
// An empty/absent --previous (first release) or previous == version (a
// republish) skips the changelog section and keeps the existing story.
import { execFileSync } from "node:child_process";
import { writeFileSync } from "node:fs";
import { isEntryPoint } from "./lib/entry.mjs";

/**
 * @typedef {{ version: string, repo: string, out: string, previous: string, rolling: boolean }} NotesArgs
 */

/**
 * @param {string[]} argv
 * @returns {NotesArgs}
 */
export function parseArgs(argv) {
  /** @type {string | undefined} */
  let version;
  /** @type {string | undefined} */
  let repo;
  /** @type {string | undefined} */
  let out;
  let previous = "";
  let rolling = false;
  for (let i = 0; i < argv.length; i++) {
    const flag = argv[i];
    if (flag === "--version") version = argv[++i];
    else if (flag === "--previous") previous = argv[++i] ?? "";
    else if (flag === "--repo") repo = argv[++i];
    else if (flag === "--out") out = argv[++i];
    else if (flag === "--rolling") rolling = true;
    else throw new Error(`unknown argument: ${flag}`);
  }
  if (!version) throw new Error("--version is required");
  if (!repo) throw new Error("--repo is required");
  if (!out) throw new Error("--out is required");
  return { version, repo, out, previous, rolling };
}

/** A merge as a changelog line. GitHub puts a pull request's title in the
 * message's body, under a subject of its own. A merge made by hand has it in
 * the subject, those before calendar versions with a "Merge: " prefix and a
 * marker of their version step.
 * @param {string} message
 * @returns {string}
 */
export function changelogLine(message) {
  const [subject, ...body] = message.split("\n").map((line) => line.trim()).filter(Boolean);
  const title = /^Merge pull request #\d+ from /.test(subject) ? body[0] ?? subject : subject;
  return title
    .replace(/^Merge:\s*/, "")
    .replace(/\s*\((?:patch|minor|major)\)\s*/g, " ")
    .replace(/\s+/g, " ")
    .trim();
}

/**
 * @param {{ version: string, repo: string, changes: string[], rolling?: boolean }} options
 * @returns {string}
 */
export function buildNotes({ version, repo, changes, rolling = false }) {
  // The rolling entry is infrastructure, not a release: the installer and
  // the in-app updater read it by its fixed tag. Its notes say exactly that
  // and nothing else — per-version changelogs live on the archive releases,
  // so the two entries never read as duplicates.
  const lines = rolling
    ? [
        // Deliberately version-free: the rolling entry is created once and
        // never edited for content, so it sinks down the releases page as
        // versioned releases stack above it.
        "Rolling release: always the newest build.",
        "The installer and the in-app updater read this entry; versions and",
        "changelogs live in the releases above.",
      ]
    : [`KeepDeck ${version}.`];
  if (!rolling && changes.length > 0) {
    lines.push("", "Changes:", ...changes.map((c) => `- ${c}`));
  }
  lines.push(
    "",
    "Install:",
    `curl -fsSL https://raw.githubusercontent.com/${repo}/main/install.sh | sh`,
  );
  return `${lines.join("\n")}\n`;
}

/**
 * @param {...string} args
 * @returns {string}
 */
function git(...args) {
  return execFileSync("git", args, { encoding: "utf8" }).trim();
}

/** Whether the checkout has the release's tag. @param {string} tag */
function hasTag(tag) {
  return git("tag", "--list", tag) === tag;
}

/**
 * @param {string} previous
 * @param {string} version
 * @returns {string[]}
 */
export function collectChanges(previous, version) {
  // A republish of the same version, or a first release with no prior
  // manifest: there is no window to report.
  if (!previous || previous === version) return [];
  if (!hasTag(previous)) return []; // a shallow checkout — degrade gracefully
  const messages = git(
    "log",
    "--first-parent",
    "--merges",
    "--reverse",
    "-z",
    "--format=%B",
    `refs/tags/${previous}..HEAD`,
  );
  return messages.split("\0").filter((message) => message.trim()).map(changelogLine);
}

/**
 * @param {string[]} [argv]
 * @returns {string}
 */
export function main(argv = process.argv.slice(2)) {
  const args = parseArgs(argv);
  // Rolling notes carry no changelog, so they need no git history either.
  const changes = args.rolling ? [] : collectChanges(args.previous, args.version);
  const notes = buildNotes({ ...args, changes });
  writeFileSync(args.out, notes);
  console.log(
    args.rolling
      ? `Wrote ${args.out}: rolling notes for ${args.version}`
      : `Wrote ${args.out}: ${changes.length} change(s) since ${args.previous || "(none)"}`,
  );
  return notes;
}

if (isEntryPoint(import.meta.url)) {
  main();
}
