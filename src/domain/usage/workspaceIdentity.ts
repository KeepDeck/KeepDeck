/** What tells one workspace from every other, as the core says it of each
 * row: a name can be another workspace's too, and an old number was used
 * again. Goes with the rows once no tab reads them. */
export type WorkspaceIdentity =
  | { kind: "token"; id: string }
  | { kind: "number"; id: string; folder: string }
  | { kind: "earlier"; id: string; folder: string; name: string };
