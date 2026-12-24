import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, join } from "node:path";
import { afterEach, describe, expect, it } from "vitest";
import { runRelease } from "./ci-release.mjs";

const sha = "a".repeat(40);
const old = "b".repeat(40);
const version = "2026.12.24.1";
const carried = "2026.1224.1";
const date = "2026-07-12T10:00:00.000Z";
const zip = "KeepDeck-macos-arm64.zip";
const payload = "KeepDeck-macos-arm64.app.tar.gz";
const files = [zip, payload, payload + ".sig"];
const rolling = [zip, "changelog.json", "latest.json"];
/** @type {string[]} */
const scratch = [];
afterEach(() => {
  for (const dir of scratch.splice(0)) rmSync(dir, { recursive: true, force: true });
});

/** @param {string} version */
function previous(version) {
  return JSON.stringify({ version, platforms: { "darwin-aarch64": { signature: "old", url: "old" } } });
}

// Fake only the Git/GitHub boundary. Keep real files, checksums, notes,
// manifest and changelog, including a lagging GitHub releases list.
function channel() {
  const assets = mkdtempSync(join(tmpdir(), "kd-files-"));
  scratch.push(assets);
  for (const file of files) writeFileSync(join(assets, file), "new " + file);
  const tags = new Map([["latest", old], ["0.41.9", old]]);
  const bodies = new Map([["latest", "Rolling"], ["0.41.9", "Older notes"]]);
  const data = new Map([
    ["latest/" + zip, "old zip"], ["latest/changelog.json", "old log"],
    ["latest/latest.json", previous("0.41.9")],
  ]);
  /** @type {string[]} */
  const writes = [];
  let interrupt = "";
  let unmerged = "";
  /** @param {string} key */
  function read(key) {
    const bytes = data.get(key);
    if (!bytes) throw new Error("Missing " + key);
    return bytes;
  }
  /** @param {string} program @param {string[]} args */
  function run(program, args) {
    const [command, verb, tag, file] = args;
    if (program === "git") {
      if (command === "merge-base") {
        if (args[2] === "refs/tags/" + unmerged) throw new Error("exit 1");
        return "";
      }
      if (command === "ls-remote") return tags.get(basename(file)) + "\t" + file;
      if (command === "tag") return [...tags.keys()].join("\n");
      if (command === "rev-parse") return verb === "HEAD" ? sha :
        tags.get(verb.split("/")[2].split("^")[0]) ?? "";
      if (command === "push") {
        expect(verb).toBe("--force-with-lease=refs/tags/latest:" + tags.get("latest"));
        tags.set("latest", file.split(":")[0]);
        return "";
      }
    }
    if (command === "api") return JSON.stringify([{ tag_name: "0.41.9", body: "Older notes" }]);
    if (command !== "release") throw new Error(args.join(" "));
    if (verb === "create") {
      expect(tags.has(tag)).toBe(false);
      tags.set(tag, args[args.indexOf("--target") + 1]);
      bodies.set(tag, args[args.indexOf("--notes") + 1]);
    } else if (verb === "download") {
      writeFileSync(join(args[6], args[4]), read(tag + "/" + args[4]));
    } else if (verb === "upload") {
      const key = tag + "/" + basename(file);
      writes.push(key);
      if (args.includes("--clobber")) {
        expect(tag).toBe("latest");
        data.delete(key);
      } else {
        expect(data.has(key)).toBe(false);
      }
      if (interrupt === key) {
        interrupt = "";
        throw new Error("Disconnected");
      }
      data.set(key, readFileSync(file, "utf8"));
    } else if (verb === "delete-asset") {
      data.delete(tag + "/" + file);
    } else if (verb !== "edit") throw new Error(args.join(" "));
    return "";
  }
  /** @param {string} tag */
  async function lookup(tag) {
    if (!bodies.has(tag)) return null;
    return {
      tag_name: tag, body: bodies.get(tag), draft: false, prerelease: false, published_at: date,
      assets: [...data.keys()].filter((key) => key.startsWith(tag + "/")).map((key) => ({ name: basename(key) })),
    };
  }
  const options = { repo: "owner/name", sha, version, assets, publish: true, run, lookup,
    changes: () => ["A change"] };
  return { data, tags, bodies, writes, options, read, fail: (/** @type {string} */ key) => { interrupt = key; },
    withhold: (/** @type {string} */ tag) => { unmerged = tag; } };
}

describe("release channel", () => {
  it("archives before switching, keeps versioned bytes and notes on a repeat", async () => {
    const { options, writes, read } = channel();
    await runRelease(options);
    expect(writes).toEqual([...files.map((f) => version + "/" + f), ...rolling.map((f) => "latest/" + f)]);
    const pointer = read("latest/latest.json");
    expect(JSON.parse(pointer).version).toBe(carried);
    expect(JSON.parse(pointer).platforms["darwin-aarch64"]).toEqual({
      url: "https://github.com/owner/name/releases/download/2026.12.24.1/" + payload,
      signature: "new " + payload + ".sig",
    });
    writes.length = 0;
    await runRelease({ ...options, changes: () => [] });
    expect(writes.every((key) => key === "latest/changelog.json")).toBe(true);
    expect(read("latest/latest.json")).toBe(pointer);
    expect(JSON.parse(read("latest/changelog.json")).releases).toEqual([
      { version, notes: "Changes:\n- A change", date }, { version: "0.41.9", notes: "Older notes" },
    ]);
  });

  it.each([...files.map((f) => version + "/" + f), ...rolling.map((f) => "latest/" + f)])(
    "can resume an interrupted upload of %s without losing the live channel", async (key) => {
      const { options, fail, tags, data, read } = channel();
      const before = new Map(data);
      fail(key);
      await expect(runRelease(options)).rejects.toThrow("Disconnected");
      for (const [file, bytes] of before) expect(read(file)).toBe(bytes);
      expect(tags.get("latest")).toBe(old);
      await runRelease(options);
      expect(tags.get("latest")).toBe(sha);
      expect(JSON.parse(read("latest/latest.json")).version).toBe(carried);
    },
  );

  it("refuses a downgrade, malformed state, a changed SHA or changed archived bytes", async () => {
    const { options, tags, data, writes } = channel();
    const check = () => runRelease({ ...options, publish: false });
    await check();
    expect(writes).toHaveLength(0);
    data.set("latest/latest.json", "no JSON");
    await expect(check()).rejects.toThrow();
    data.set("latest/latest.json", previous("2026.1225.0"));
    await expect(check()).rejects.toThrow("downgrade");
    data.set("latest/latest.json", previous("0.41.8"));
    await expect(check()).rejects.toThrow("Missing the tag");
    data.set("latest/latest.json", previous("0.41.9"));
    tags.set(version, old);
    await expect(check()).rejects.toThrow("another commit");
    tags.delete(version);
    await runRelease(options);
    data.set(version + "/" + payload, "changed");
    writes.length = 0;
    await expect(runRelease(options)).rejects.toThrow("checksum");
    expect(writes).toHaveLength(0);
  });

  it("refuses a commit older than the release it would replace, whatever its date", async () => {
    const { options, withhold, writes, tags } = channel();
    withhold("0.41.9");
    await expect(runRelease({ ...options, publish: false })).rejects.toThrow("without the released 0.41.9");
    await expect(runRelease(options)).rejects.toThrow("without the released 0.41.9");
    // One that never went live counts as well: latest.json still says 0.41.9.
    tags.set("2026.12.24", old);
    withhold("2026.12.24");
    await expect(runRelease(options)).rejects.toThrow("without the released 2026.12.24");
    expect(writes).toEqual([]);
  });

  it("takes the changes since the live version, by its tag", async () => {
    const { options, tags, data } = channel();
    tags.set("2026.12.24", old);
    data.set("latest/latest.json", previous("2026.1224.0"));
    /** @type {string[][]} */
    const windows = [];
    await runRelease({ ...options, changes: (...window) => { windows.push(window); return []; } });
    expect(windows).toEqual([["2026.12.24", version]]);
  });

  it("only bootstraps on explicit absence, never on a failed lookup", async () => {
    const { options, tags, data, bodies, writes, read } = channel();
    await expect(runRelease({ ...options, lookup: async () => { throw new Error("offline"); } }))
      .rejects.toThrow("offline");
    expect(writes).toEqual([]);
    tags.clear();
    bodies.clear();
    data.clear();
    await runRelease(options);
    expect(tags.get("latest")).toBe(sha);
    expect(JSON.parse(read("latest/latest.json")).version).toBe(carried);
  });
});
