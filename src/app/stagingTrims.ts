/**
 * What staging could not hand agents whole, project by project — a skill
 * larger than one may be, a link leading out of one, a SKILL.md nobody should
 * read. The user's to fix, in the skill's own folder.
 *
 * A STANDING CONDITION, not an event: each stage replaces what was said about
 * its project before — by any lifetime that held its id — an empty list
 * included; a library edit drops everything said, since the next stage says
 * it again if it is still true; and a lifetime that is gone is forgotten with
 * it. Nothing expires on a timer.
 */
import type { StagingTrim } from "../domain/skills";

/** A stage's verdict on one skill, with the project lifetime whose stage
 * said it, named as it was named then. */
export interface ProjectTrim extends StagingTrim {
  projectId: string;
  projectInstance: string;
  projectName: string;
}

export interface StagingTrimStore {
  get(): readonly ProjectTrim[];
  subscribe(listener: () => void): () => void;
  /** One stage's word on one project: replaces what was said under its id
   * before, an empty list included. */
  record(project: { id: string; instance: string; name: string }, trims: readonly StagingTrim[]): void;
  /** Lifetimes gone: only what the live ones' stages said stands. */
  keep(liveInstances: readonly string[]): void;
  /** The library moved: nothing said about it stands until a stage says it
   * again. */
  clear(): void;
}

const sameTrim = (a: ProjectTrim, b: ProjectTrim): boolean =>
  a.projectId === b.projectId &&
  a.projectInstance === b.projectInstance &&
  a.projectName === b.projectName &&
  a.scope === b.scope &&
  a.skill === b.skill &&
  a.kind === b.kind &&
  a.path === b.path &&
  a.count === b.count;

export function createStagingTrimStore(): StagingTrimStore {
  let current: readonly ProjectTrim[] = [];
  const listeners = new Set<() => void>();
  function publish(next: readonly ProjectTrim[]): void {
    // Compared by CONTENT: every stage re-records its project, and a stage
    // that found the same must not wake every surface reading it.
    if (next.length === current.length && next.every((trim, i) => sameTrim(trim, current[i]))) return;
    current = next;
    for (const listener of [...listeners]) listener();
  }
  return {
    get: () => current,
    subscribe(listener) {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    record(project, trims) {
      publish([
        ...current.filter((trim) => trim.projectId !== project.id),
        ...trims.map((trim) => ({
          ...trim,
          projectId: project.id,
          projectInstance: project.instance,
          projectName: project.name,
        })),
      ]);
    },
    keep(liveInstances) {
      const live = new Set(liveInstances);
      publish(current.filter((trim) => live.has(trim.projectInstance)));
    },
    clear() {
      publish([]);
    },
  };
}

/** The app's one store, a module singleton for the reason the arm refusals
 * are one: the surfaces that show it are mounted far from the composition
 * root that fills it. */
export const stagingTrims = createStagingTrimStore();
