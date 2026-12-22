/** What tells one workspace from every other, as the core says it of each
 * row: a name can be another workspace's too, and an old number was used
 * again. Goes with the rows once no tab reads them. */
export type WorkspaceIdentity =
  | { kind: "token"; id: string }
  | { kind: "number"; id: string; folder: string }
  | { kind: "earlier"; id: string; folder: string; name: string };

export function sameWorkspace(one: WorkspaceIdentity, other: WorkspaceIdentity): boolean {
  if (one.id !== other.id) return false;
  switch (one.kind) {
    case "token":
      return other.kind === "token";
    case "number":
      return other.kind === "number" && one.folder === other.folder;
    case "earlier":
      return other.kind === "earlier" && one.folder === other.folder && one.name === other.name;
  }
}
