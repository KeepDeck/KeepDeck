import type { UsedProject } from "../../ipc/generated/usage/UsedProject";
import type { ProjectIdentity } from "../../ipc/generated/usage/ProjectIdentity";
import { formatDays } from "../format";
import type { GroupName } from "./statsNames";

/**
 * What a project that was used is called. One the deck still has goes by
 * the name it has there now, so a rename shows at once; any other by the last
 * name the ledger knows, and says that it is closed.
 */

/** A project of the deck, as far as a name needs it. */
export interface DeckProject {
  id: string;
  name: string;
  folders: readonly { path: string }[];
}

/** One text per project: a list's key, a menu's value. */
export function projectKey(identity: ProjectIdentity): string {
  return JSON.stringify(Object.entries(identity).sort());
}

/** The deck's own project behind it, if it is still there. A number was
 * used again, so there the folder has to be one of its own; an earlier
 * holder of one is never there. */
function inDeck({ identity }: UsedProject, deck: readonly DeckProject[]): DeckProject | undefined {
  if (identity.kind === "earlier") return undefined;
  return deck.find(({ id, folders }) => id === identity.id
    && (identity.kind === "token" || folders.some(({ path }) => path === identity.folder)));
}

/** The names of projects that stand in one list, by `projectKey`. Two of
 * one name are told apart by their folders, or in one folder by the days
 * they were used; `today` leaves its year out of these. One given twice is
 * no other one. */
export function projectNames(
  projects: readonly UsedProject[],
  deck: readonly DeckProject[],
  today: string,
): ReadonlyMap<string, GroupName> {
  const each = new Map(projects.map((used) => [projectKey(used.identity), used]));
  const named = [...each.values()].map((used) => {
    const live = inDeck(used, deck);
    return { used, live: live !== undefined, name: live?.name ?? used.name, folder: live?.folders.length === 1 ? live.folders[0].path : used.folder };
  });
  return new Map(
    named.map((one) => {
      const twins = named.filter((other) => other !== one && other.name === one.name);
      const apart = twins.some((twin) => twin.folder === one.folder)
        ? formatDays(one.used.first, one.used.last, "to", today)
        : shortestTail(one.folder, twins.map((twin) => twin.folder));
      const source = [one.live ? null : "closed", twins.length === 0 ? null : apart].filter((part) => part !== null).join(", ");
      return [projectKey(one.used.identity), { name: one.name, source: source === "" ? null : source }];
    }),
  );
}

/** As much of the end of `path` as tells it from every one of `others`. */
function shortestTail(path: string, others: readonly string[]): string {
  const parts = path.split("/").filter((part) => part !== "");
  for (let count = 1; count <= parts.length; count += 1) {
    const tail = parts.slice(-count).join("/");
    if (!others.some((other) => other === tail || other.endsWith(`/${tail}`))) return tail;
  }
  return path;
}

/** A name and what stands quietly beside it, in one line. */
export function wholeName({ name, source }: GroupName): string {
  return source === null ? name : `${name} · ${source}`;
}
