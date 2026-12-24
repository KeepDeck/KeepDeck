// Both the read-only preflight and the serialized writer start from a
// full checkout. Never rely on the state seen before the signing build.
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { mkdtempSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fetchRelease } from "./github-release-state.mjs";
import { isEntryPoint } from "./lib/entry.mjs";
import { isRecord } from "./lib/guards.mjs";
import { buildChangelog, listReleases } from "./release-changelog.mjs";
import { buildManifest } from "./release-manifest.mjs";
import { buildNotes, collectChanges } from "./release-notes.mjs";
import { appVersion, compareVersions, isReleaseTag, isReleaseVersion } from "./release-version.mjs";

const zip = "KeepDeck-macos-arm64.zip";
const payload = "KeepDeck-macos-arm64.app.tar.gz";
const files = [zip, payload, payload + ".sig"];
const manifest = "latest.json";

/** @param {string} path */
function digest(path) {
  const bytes = readFileSync(path);
  if (!bytes.length) throw new Error("Empty asset " + path);
  return createHash("sha256").update(bytes).digest("hex");
}

/** @param {unknown} data @param {string} tag */
function metadata(data, tag) {
  if (!isRecord(data) || data.tag_name !== tag || !Array.isArray(data.assets) ||
      data.draft !== false || data.prerelease !== false || typeof data.published_at !== "string" ||
      !Number.isFinite(Date.parse(data.published_at)) || typeof data.body !== "string") {
    throw new Error("Invalid release metadata for " + tag);
  }
  const names = new Set(data.assets.map((asset) => {
    if (!isRecord(asset) || typeof asset.name !== "string") throw new Error("Invalid asset");
    return asset.name;
  }));
  return { names, notes: data.body, date: data.published_at };
}

/** The version the live channel offers, in the form the app carries. @param {string} path */
function offeredVersion(path) {
  const data = JSON.parse(readFileSync(path, "utf8"));
  if (!isRecord(data) || typeof data.version !== "string" || !/^\d+\.\d+\.\d+$/.test(data.version) ||
      !isRecord(data.platforms) || !isRecord(data.platforms["darwin-aarch64"])) {
    throw new Error("Invalid latest.json");
  }
  const target = data.platforms["darwin-aarch64"];
  if (typeof target.url !== "string" || !target.url || typeof target.signature !== "string" || !target.signature) {
    throw new Error("Missing macOS payload in latest.json");
  }
  return data.version;
}

/**
 * @typedef {{
 *   repo: string, sha: string, version: string, assets: string, publish: boolean,
 *   run: (program: string, args: string[]) => string,
 *   lookup: (tag: string) => Promise<unknown>,
 *   changes: typeof collectChanges
 * }} Release
 */

/** @param {Release} options */
export async function runRelease(options) {
  const scratch = mkdtempSync(join(tmpdir(), "kd-release-"));
  try {
    await release(options, scratch);
  } finally {
    rmSync(scratch, { recursive: true, force: true });
  }
}

/** @param {Release} options @param {string} scratch */
async function release({ repo, sha, version, assets, publish, run, lookup, changes }, scratch) {
  /** @param {...string} args */
  const git = (...args) => run("git", args).trim();
  /** @param {...string} args */
  const gh = (...args) => run("gh", ["release", ...args]);
  if (!isReleaseVersion(version) || !/^[0-9a-f]{40}$/.test(sha) || git("rev-parse", "HEAD") !== sha) {
    throw new Error("Invalid version or checkout");
  }
  git("merge-base", "--is-ancestor", "HEAD", "origin/main");
  const tags = git("tag", "--list").split("\n");
  const newer = tags.find((tag) => isReleaseTag(tag) && compareVersions(tag, version) > 0);
  if (newer) throw new Error("Refusing downgrade from " + newer);
  // The date says when a release is made, not what it holds. The newest one
  // may have stopped before it went live, so it is read from the tags.
  const last = tags.filter((tag) => isReleaseTag(tag) && tag !== version).sort(compareVersions).at(-1);
  if (last) {
    try {
      git("merge-base", "--is-ancestor", "refs/tags/" + last, "HEAD");
    } catch (cause) {
      throw new Error("Refusing a commit without the released " + last, { cause });
    }
  }
  if (tags.includes(version) && git("rev-parse", "refs/tags/" + version + "^{commit}") !== sha) {
    throw new Error("Version tag points to another commit");
  }
  /** @param {string} tag */
  async function get(tag) {
    const data = await lookup(tag);
    return data === null ? null : metadata(data, tag);
  }
  const rolling = await get("latest");
  let archive = await get(version);
  if ((archive && !tags.includes(version)) || (rolling && !tags.includes("latest"))) {
    throw new Error("Missing local release tag, refresh the checkout");
  }
  const backup = join(scratch, "previous");
  mkdirSync(backup);
  /** @param {string} tag @param {string} file @param {string} dir */
  function download(tag, file, dir) {
    gh("download", tag, "--pattern", file, "--dir", dir);
    return join(dir, file);
  }
  const offered = rolling?.names.has(manifest)
    ? offeredVersion(download("latest", manifest, backup)) : "";
  if (offered && compareVersions(offered, appVersion(version)) > 0) throw new Error("Refusing manifest downgrade");
  const previous = offered && tags.find((tag) => isReleaseTag(tag) && appVersion(tag) === offered);
  if (previous === undefined) throw new Error("Missing the tag of the live version " + offered);
  if (previous === version && !archive) throw new Error("Missing current version archive");
  if (!publish) return;

  /** @param {string} tag @param {string} file */
  function verify(tag, file) {
    const dir = mkdtempSync(join(scratch, "verify-"));
    if (digest(download(tag, file, dir)) !== digest(join(assets, file))) {
      throw new Error("Asset checksum mismatch for " + tag + "/" + file);
    }
  }
  for (const file of files) {
    digest(join(assets, file));
    if (archive?.names.has(file)) verify(version, file);
  }
  const history = listReleases(repo, run);
  if (!archive) {
    // The rolling manifest can be absent after a hard interruption.
    const floor = previous || buildChangelog(history).releases.find((entry) =>
      compareVersions(entry.version, version) < 0)?.version || "";
    const notes = buildNotes({ repo, version, changes: changes(floor, version) });
    gh("create", version, "--target", sha, "--title", "KeepDeck " + version, "--notes", notes, "--latest");
    const ref = "refs/tags/" + version;
    if (git("ls-remote", "--refs", "origin", ref).split("\t")[0] !== sha) {
      throw new Error("New archive tag points to another commit");
    }
    archive = await get(version);
    if (!archive) throw new Error("Archive not visible yet, retry publish");
  }
  for (const file of files) {
    if (archive.names.has(file)) continue;
    gh("upload", version, join(assets, file));
    verify(version, file);
  }
  const { notes, date } = archive;
  const changelog = buildChangelog(history, { version, notes, date });
  const pointer = buildManifest({
    version, repo, payloads: { "darwin-aarch64": join(assets, payload) },
  }, undefined, () => new Date(date));
  writeFileSync(join(assets, "changelog.json"), JSON.stringify(changelog, null, 2) + "\n");
  writeFileSync(join(assets, manifest), JSON.stringify(pointer, null, 2) + "\n");

  const tag = rolling && git("rev-parse", "refs/tags/latest");
  const info = ["--title", "KeepDeck latest", "--notes",
    buildNotes({ version, repo, changes: [], rolling: true }), "--latest=false"];
  if (rolling) gh("edit", "latest", ...info);
  else gh("create", "latest", "--target", sha, ...info);

  // The installer still uses the fixed ZIP URL. Leave the old rolling
  // payload alone so cached pre-migration manifests continue to work.
  for (const file of [zip, "changelog.json"]) {
    if (rolling?.names.has(file)) download("latest", file, backup);
  }
  /** @type {Array<() => void>} */
  const undo = [];
  /** @param {string} file */
  function replace(file) {
    const old = join(backup, file);
    if (rolling?.names.has(file)) {
      if (digest(old) === digest(join(assets, file))) return;
      undo.push(() => gh("upload", "latest", old, "--clobber"));
    } else {
      undo.push(() => gh("delete-asset", "latest", file, "--yes"));
    }
    gh("upload", "latest", join(assets, file), "--clobber");
    verify("latest", file);
  }
  try {
    replace(zip);
    replace("changelog.json");
    if (tag && tag !== sha) {
      undo.push(() => git("push", "--force-with-lease=refs/tags/latest:" + sha, "origin", tag + ":refs/tags/latest"));
      git("push", "--force-with-lease=refs/tags/latest:" + tag, "origin", sha + ":refs/tags/latest");
    }
    replace(manifest);
  } catch (error) {
    for (const restore of undo.reverse()) {
      try { restore(); } catch (failure) { console.error("Rollback failed", failure); }
    }
    throw error;
  }
}

if (isEntryPoint(import.meta.url)) {
  const { GH_REPO: repo, GH_TOKEN: token, RELEASE_SHA: sha, RELEASE_VERSION: version } = process.env;
  const mode = process.argv[2];
  if (!repo || !sha || !version || (mode !== "check" && mode !== "publish")) throw new Error("Invalid release arguments");
  await runRelease({
    repo, sha, version,
    assets: "assets", publish: mode === "publish", changes: collectChanges,
    run: (program, args) => execFileSync(program, args, { encoding: "utf8", maxBuffer: 8 * 1024 * 1024 }),
    lookup: async (tag) => {
      const response = await fetchRelease({ repo, tag, token });
      return response ? response.json() : null;
    },
  });
}
