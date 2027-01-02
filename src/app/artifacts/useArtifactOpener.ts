import { openArtifactByRef } from "./entryPoints";

/** Open the artifact `ref` names in `projectId` in the browser: the
 * registry's own ladder resolves its live address at the click. Resolves
 * with the address it opened. */
export type ArtifactOpener = (projectId: string, ref: string | null) => Promise<string>;

const open: ArtifactOpener = (projectId, ref) => openArtifactByRef(projectId, ref);

/** The artifact opener port. Stable across renders. */
export function useArtifactOpener(): ArtifactOpener {
  return open;
}
