import type { GitRemote } from "@keepdeck/plugin-api";

export const prefix = "refs/remotes/";

// A remote name can itself contain a slash. Never split the ref at the first slash.
export function resolveTracking(reference: string, remotes: GitRemote[]) {
  const matches = remotes.filter(r => reference.startsWith(prefix + r.name + "/"));
  if (matches.length !== 1 || !matches[0].url) return;
  const remote = matches[0].name;
  return { remote, merge: "refs/heads/" + reference.slice(prefix.length + remote.length + 1) };
}
