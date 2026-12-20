// @ts-check
import { createHash } from "node:crypto";
import { constants } from "node:fs";
import { lstat, open, readdir } from "node:fs/promises";
import { join } from "node:path";

// Match src-tauri/src/skills/fingerprint.rs. A staged tree is writable
// through the CLI. Its cached .keepdeck-fingerprint is not proof of equality.
const MAX_BYTES = 256 * 1024 * 1024;
const MAX_ENTRIES = 10_000;

/** Read manifests from the same bytes we compare. Assets are streamed,
 * never retained. A symlink or special file invalidates the entire view.
 * @param {string | null} dir */
export async function snapshot(dir) {
  const hash = createHash("sha256");
  /** @type {Map<string,string>} */
  const manifests = new Map();
  let entries = 0;
  let bytes = 0;
  const buffer = Buffer.allocUnsafe(64 * 1024);

  /** @param {string} folder @param {string} relative */
  async function visit(folder, relative) {
    const before = await lstat(folder, { bigint: true });
    if (!before.isDirectory()) throw new Error("Invalid skills directory");
    const names = await readdir(folder, { encoding: "buffer" });
    for (const raw of names.sort(Buffer.compare)) {
      const name = raw.toString();
      if (!raw.equals(Buffer.from(name))) throw new Error("Invalid skill path");
      if (!relative && name === ".keepdeck-fingerprint") continue;
      if (++entries > MAX_ENTRIES) throw new Error("Too many staged entries");
      const path = join(folder, name);
      const key = relative ? relative + "/" + name : name;
      const stat = await lstat(path, { bigint: true });
      if (stat.isDirectory()) {
        hash.update("d" + key + "\0");
        await visit(path, key);
        continue;
      }
      if (!stat.isFile() || (bytes += Number(stat.size)) > MAX_BYTES) throw new Error("Invalid skill file");
      hash.update((stat.mode & 0o111n ? "x" : "f") + key + "\0");
      const size = Buffer.alloc(8);
      size.writeBigUInt64LE(stat.size);
      hash.update(size);
      const handle = await open(path, constants.O_RDONLY | constants.O_NOFOLLOW | constants.O_NONBLOCK);
      try {
        const manifest = name === "SKILL.md" && relative && !relative.includes("/") && !relative.startsWith(".");
        /** @type {Buffer[]} */
        const chunks = [];
        for (let left = Number(stat.size); left > 0;) {
          const { bytesRead } = await handle.read(buffer, 0, Math.min(left, buffer.length), null);
          if (!bytesRead) throw new Error("Changed skill file");
          const chunk = buffer.subarray(0, bytesRead);
          hash.update(chunk);
          if (manifest) chunks.push(Buffer.from(chunk));
          left -= bytesRead;
        }
        const after = await handle.stat({ bigint: true });
        if (after.ino !== stat.ino || after.dev !== stat.dev || after.ctimeNs !== stat.ctimeNs) {
          throw new Error("Changed skill file");
        }
        if (manifest) manifests.set(relative, Buffer.concat(chunks).toString());
      } finally {
        await handle.close();
      }
    }
    const after = await lstat(folder, { bigint: true });
    if (after.ino !== before.ino || after.dev !== before.dev || after.ctimeNs !== before.ctimeNs) {
      throw new Error("Changed skill directory");
    }
  }

  if (dir !== null) await visit(dir, "");
  return { dir, manifests, digest: "sha256:" + hash.digest("hex") };
}
