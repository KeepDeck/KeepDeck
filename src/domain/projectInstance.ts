/**
 * One project lifetime inside the running app.
 *
 * A project's public id names it for its whole life and is never handed to
 * another (older decks' `ws-N` included). This token names ONE run's hold on
 * it: deliberately omitted from persistence and minted again at every
 * hydrate, so a runtime reference resolves only within the run, and a
 * reference that outlived a close resolves to nothing. It is a
 * string (rather than a Symbol) because the same lifetime must cross the
 * plugin RPC boundary and serve as a React key.
 */
declare const projectInstanceBrand: unique symbol;
export type ProjectInstance = string & {
  readonly [projectInstanceBrand]: "ProjectInstance";
};

export interface ProjectRef {
  id: string;
  instance: ProjectInstance;
}

// The salt protects live state across a dev HMR reload that resets the module
// counter. This is identity, not a secret; Math.random is sufficient here.
const runtimeSalt = `${Date.now().toString(36)}-${Math.random()
  .toString(36)
  .slice(2)}`;
let nextInstance = 0;

export function createProjectInstance(): ProjectInstance {
  nextInstance += 1;
  const instance = `project-${runtimeSalt}-${nextInstance}`;
  if (!isProjectInstance(instance)) throw new Error(`${instance} is not a project instance`);
  return instance;
}

/** Whether `value` reads as a project instance this module minted —
 * `project-<salt>-<n>`: what a ref carried across a boundary (a plugin's
 * key, a notification) is checked against before it is trusted as one. */
export function isProjectInstance(value: unknown): value is ProjectInstance {
  return typeof value === "string" && /^project-[0-9a-z]+-[0-9a-z]*-\d+$/.test(value);
}

/** A lifetime minted here and given to no project: what a ref whose
 * instance this app never minted is carried as. It names nothing, so it
 * resolves the way a stale lifetime does — never to a project that
 * happens to hold the same public id. */
export const UNMINTED_INSTANCE: ProjectInstance = createProjectInstance();

/** `value` as a lifetime: itself when this app minted it, else
 * [`UNMINTED_INSTANCE`]. */
export function projectInstanceOf(value: string): ProjectInstance {
  return isProjectInstance(value) ? value : UNMINTED_INSTANCE;
}
