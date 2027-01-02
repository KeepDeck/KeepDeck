import { invoke } from "@tauri-apps/api/core";
import type { WriteSource } from "../domain/lifecycle";
import type { SkillScope, StagingTrim } from "../domain/skills";
import { writerWire } from "./writeSource";

/** One stored library skill (mirrors the Rust `SkillDto`). A `bundled`
 * row is READ-ONLY: the tier ships with the app; mutations refuse
 * Rust-side and this module's own mutation mapper throws on the scope
 * (the programming-error backstop — the TS door never issues one). */
export interface StoredSkill {
  scope: "global" | "project" | "bundled";
  projectId: string | null;
  name: string;
  content: string;
}

/** A project's staged skill views (mirrors the Rust `SkillStagingDto`).
 * Deliberately its OWN interface, not an alias of the plugin contract's
 * `SpawnSkillsInput`: the wire may one day carry host-only fields a
 * sandboxed plugin must not see, and the two shapes must be free to
 * diverge (the host narrows when it feeds hook input). */
export interface SkillsStagingViews {
  /** The bare standard layout (`<skill>/SKILL.md` at the top level), and
   * each staged skill as text. */
  dir: string;
  skills: { name: string; content: string }[];
}

/** A stage's answer (mirrors the Rust `StagingAnswer`): the views — null when
 * nothing stages — and what it could not hand agents whole. The views keep
 * exactly their own shape: what a spawn is handed never carries the report. */
export interface SkillsStage {
  view: SkillsStagingViews | null;
  trims: StagingTrim[];
}

/** A stored row the host judged unfit to hand any agent, in the wire's own
 * terms — the scope and project of a `StoredSkill`, and its name. */
export type ExcludedSkill = Pick<StoredSkill, "scope" | "projectId" | "name">;

/** A scope in the shape the wire carries. Typed as the stored row's own two
 * fields, not an inferred literal, so this and the domain's `skillScopeOf` —
 * which is exactly its inverse — cannot drift apart silently; the round trip is
 * pinned in this module's suite. The MAPPING direction only: bundled rows
 * arrive on reads and never leave — a bundled scope here is a programming
 * error, thrown loudly (the Rust side owns the real refusal). */
const wire = (scope: SkillScope): Pick<StoredSkill, "scope" | "projectId"> => {
  if (scope.kind === "bundled") {
    throw new Error(
      "bundled skills ship with KeepDeck — mutations address your own library",
    );
  }
  return scope.kind === "global"
    ? { scope: "global", projectId: null }
    : { scope: "project", projectId: scope.projectId };
};

/** The raw library read — THROWS on a backend error, for callers that must
 * tell "empty" from "unreachable" (a failed-save reload keeps its stale
 * list rather than showing an empty lie). */
export async function fetchSkills(): Promise<StoredSkill[]> {
  return await invoke<StoredSkill[]>("skills_list");
}

/**
 * Write one skill's SKILL.md. Throws on failure — a save the user asked for
 * must not silently vanish.
 *
 * `expectNew` says this is a CREATE, and the backend then refuses a name that
 * is already taken. The dialog checks the name too, but only against the
 * library it managed to list; this is the check that cannot be skipped by a
 * read that failed.
 */
export async function saveSkill(
  scope: SkillScope,
  name: string,
  content: string,
  expectNew: boolean,
  writer: WriteSource | null,
): Promise<void> {
  await invoke("skills_save", { ...wire(scope), name, content, expectNew, writer: writerWire(writer) });
}

/** Remove one skill (its whole directory). Throws on failure. */
export async function deleteSkill(scope: SkillScope, name: string, writer: WriteSource | null): Promise<void> {
  await invoke("skills_delete", { ...wire(scope), name, writer: writerWire(writer) });
}

/** Rename one skill by moving its directory — assets travel along. Throws
 * on failure (a name collision included). */
export async function renameSkill(scope: SkillScope, from: string, to: string, writer: WriteSource | null): Promise<void> {
  await invoke("skills_rename", { ...wire(scope), from, to, writer: writerWire(writer) });
}

/** Rebuild and fetch a project's staging; `excluded` rows stage nowhere.
 * THROWS when the stage failed: a failure is not "no skills", and what it
 * costs is the caller's to decide. */
export async function stageSkills(
  projectId: string,
  excluded: readonly ExcludedSkill[],
): Promise<SkillsStage> {
  return await invoke<SkillsStage>("skills_stage", { projectId, excluded });
}
