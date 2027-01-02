/**
 * The artifacts notification producers (§D2's producer half): one
 * notification per FIRST publish of a NEW artifact, one per delete call;
 * republish is badge-only (the publish command's own note carries the
 * iteration news; the center must not stack it).
 *
 * The producers ride the command layer, not the store: they read the
 * publish result's `isNew` (D2's rule — from the IPC result, which
 * carries it) and the delete outcome, and they know the project
 * lifetime for the typed source.
 */
import { notify } from "../notificationCenter";
import { artifactSource, type ArtifactEvent } from "./entryPoints";

export interface ProducerDeps {
  projects: () =>
    | readonly { id: string; name: string }[]
    | null;
}

/** Announce one artifact event: first-publish or delete. Republish never
 * arrives here (the command layer calls this only on isNew / deleted). */
export function announceArtifact(
  event: ArtifactEvent,
  deps: ProducerDeps,
): void {
  const project = deps
    .projects()
    ?.find((w) => w.id === event.projectId);
  const projectName = project?.name ?? event.projectId;
  const source = artifactSource(event);
  if (event.kind === "published") {
    notify({
      title: `${event.paneLabel} published an artifact`,
      body: `${event.slug} · ${projectName} — click to open it in the browser`,
      source,
      // Same-artifact publishes replace, never stack (a flapping slug
      // holds one slot). Deletes carry their own lane — see below.
      tag: `artifacts:${event.projectId}:${event.slug}`,
    });
    return;
  }
  notify({
    title: `${event.paneLabel} removed an artifact`,
    body: `${event.slug} · ${projectName}`,
    source,
    // A DISTINCT tag from the publish announce: the center replaces
    // same-tag entries, and one shared tag would let a delete eat the
    // publish's slot (and a resurrection's republish eat the delete's)
    // — the true story needs both lanes.
    tag: `artifacts-del:${event.projectId}:${event.slug}`,
  });
}
