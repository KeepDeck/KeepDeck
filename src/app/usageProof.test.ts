import { afterEach, describe, expect, it, vi } from "vitest";
import type { SessionFiles, SessionRow, StoreRow, UsageProof } from "@keepdeck/plugin-api";
import { sessionFiles } from "./usageProof";

const files = vi.hoisted(() => new Map<string, StoreRow[]>());
const saved = vi.hoisted(() => ({ path: null as string | null }));

vi.mock("../ipc/usage", () => ({
  readEveryRow: (path: string) => Promise.resolve(files.get(path) ?? []),
  savedTotals: () => Promise.resolve(saved.path),
}));
vi.mock("../ipc/log", () => ({ log: { warn: vi.fn() } }));

const start = (name: string): SessionRow => ({ kind: "start", at: 1, name });

/** Each row is a start named by its record. */
const proof = (own: () => Promise<SessionFiles>): UsageProof => ({
  watches: [],
  files: own,
  read: (rows) => rows.map(({ record }) => start(String(record.name))),
});

/** The files of the session `s`, and those of another. */
const found = (...own: string[]) => () => Promise.resolve({ bySession: new Map([["t", ["another's"]], ["s", own]]), complete: true });

afterEach(() => {
  files.clear();
  saved.path = null;
});

describe("what the files of a session say", () => {
  it("is the agent's own files first, then what was saved", async () => {
    for (const path of ["own", "saved", "another's"]) files.set(path, [{ watch: 0, record: { name: path } }]);
    saved.path = "saved";
    expect(await sessionFiles(proof(found("own")), "s")).toEqual([{ rows: [start("own")] }, { rows: [start("saved")] }]);
  });

  it("is what was saved where the agent's folder cannot be read", async () => {
    files.set("saved", [{ watch: 0, record: { name: "saved" } }]);
    saved.path = "saved";
    expect(await sessionFiles(proof(() => Promise.reject(new Error("gone"))), "s")).toEqual([{ rows: [start("saved")] }]);
  });

  it("is nothing where there is neither", async () => {
    expect(await sessionFiles(proof(found()), "s")).toEqual([]);
    expect(await sessionFiles(proof(found()), "u")).toEqual([]);
  });
});
