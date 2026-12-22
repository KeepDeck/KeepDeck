import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { describe, expect, it, vi } from "vitest";
import type { FsEntry, SessionRow, StoreRow } from "@keepdeck/plugin-api";
import { claudeUsageProof } from "./usageProof";

/** The plugin's half of the files pinned for both sides; the reader's is in
 * `src-tauri/src/session_tail/claude_session_tests.rs`. */
const { rows, facts }: { rows: Record<string, StoreRow[]>; facts: SessionRow[] } = JSON.parse(
  readFileSync(fileURLToPath(new URL("../conformance/proof/reads.json", import.meta.url)), "utf8"),
);

const entry = (path: string, kind: "dir" | "file"): FsEntry => ({ name: path.slice(path.lastIndexOf("/") + 1), path, kind });

function proofOver(folders: Record<string, readonly string[] | Error> | null) {
  const readDir = vi.fn((path: string) => {
    if (folders === null) return Promise.reject(new Error("EACCES"));
    if (path === "~/.claude/projects") return Promise.resolve([...Object.keys(folders).map((name) => entry(`/p/${name}`, "dir")), entry("/p/s.jsonl", "file")]);
    const files = folders[path.slice("/p/".length)];
    return files instanceof Error ? Promise.reject(files) : Promise.resolve(files.map((name) => entry(`${path}/${name}`, "file")));
  });
  return claudeUsageProof({ readDir });
}

describe("the proof of a claude session", () => {
  it("asks for the rows the reader's test looks for", async () => {
    await expect(`${JSON.stringify(proofOver({}).watches, null, 2)}\n`).toMatchFileSnapshot("../conformance/proof/watches.json");
  });

  it.each(Object.entries(rows))("reads the same out of %s", (_, handedOver) => {
    expect(proofOver({}).read(handedOver)).toEqual(facts);
  });

  it("dates nothing by a row whose time cannot be read", () => {
    const total = { watch: 1, record: { startTime: 1, modelUsage: {}, totalDuration: 5 } };
    const told = proofOver({}).read([{ watch: 3, record: { timestamp: "2026-03-04T10:00:00.000Z" } }, { watch: 0, record: { timestamp: "no time" } }, total]);
    expect(told).toEqual([{ kind: "total", began: 1, counts: [], behind: null, next: null, running: 5 }]);
  });

  it("finds each transcript under its session's own id, and says whether it saw every folder", async () => {
    const folders = { one: ["other.jsonl", "s.jsonl.bak"], two: ["s.jsonl"], three: ["s.jsonl"] };
    const found = { bySession: new Map([["other", ["/p/one/other.jsonl"]], ["s", ["/p/two/s.jsonl", "/p/three/s.jsonl"]]]), complete: true };
    expect(await proofOver(folders).files()).toEqual(found);
    expect(await proofOver({ closed: new Error("EACCES"), ...folders }).files()).toEqual({ ...found, complete: false });
    expect(await proofOver(null).files()).toEqual({ bySession: new Map(), complete: false });
  });
});
