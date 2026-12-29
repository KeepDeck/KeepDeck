import { invoke } from "@tauri-apps/api/core";
import type { ArtifactMetaRow } from "../domain/artifacts/rowRef";
import type { ArtifactVersionRow } from "../domain/artifacts/model";
import { taggedAs } from "./codes";
import type { ArtifactsEnabling } from "./generated/artifacts/ArtifactsEnabling";

export type { ArtifactMetaRow, ArtifactVersionRow, ArtifactsEnabling };

/**
 * The artifacts feature's Rust surface — the enable pair (§B11: the
 * store claim and the display server ride together) and the artifact_*
 * command handlers (§D1: the workspace is host fact in the payload,
 * never an agent argument). Throws on failure — callers decide how loudly to
 * react. Read and publish reject with generated ArtifactFailure tags.
 */

/** Claim the artifacts store root and start the display server
 * (idempotent). Resolves to the display server's port; refused with an
 * `ArtifactsEnabling` (./generated/artifacts). */
export async function artifactsEnable(): Promise<number> {
  return await invoke<number>("artifacts_enable");
}

const ENABLING: Record<ArtifactsEnabling["kind"], true> = { "no-root": true, claim: true, listen: true, tick: true };

/** Whether a thrown value is the artifacts' coded refusal to go on. */
export function isArtifactsEnabling(value: unknown): value is ArtifactsEnabling {
  return taggedAs(value, "kind", ENABLING);
}

/** Tear the display server down (bye to open pages) and release the
 * store claim. Idempotent. */
export async function artifactsDisable(): Promise<void> {
  await invoke("artifacts_disable");
}

/** Who writes, beside the workspace: an agent's team and pane, which the
 * store's commit gate asks about — absent for the person at the UI. */
export interface ArtifactWriter {
  team?: string | null;
  pane?: string | null;
}

export interface ArtifactPublishPayload extends ArtifactWriter {
  workspaceId: string;
  cwd: string | null;
  slug?: string;
  title: string;
  format: "html";
  path?: string;
  content?: string;
  message?: string;
  autoOpen: boolean;
}

export async function artifactPublish(
  payload: ArtifactPublishPayload,
): Promise<PublishIpcResult> {
  return await invoke("artifact_publish", { payload });
}

/** The publish result (mirrors Rust `PublishResult`): urls null while
 * the display server is down — a publish never fails on that. `isNew`
 * rides the IPC (the notification producers) even though the
 * agent-facing wire drops it. */
export interface PublishIpcResult {
  slug: string;
  version: number;
  isNew: boolean;
  url: string | null;
  indexUrl: string | null;
}

export async function artifactList(payload: {
  workspaceId: string;
}): Promise<ArtifactMetaRow[]> {
  return await invoke("artifact_list", { payload });
}

/** One artifact's history, oldest first. Separate from the listing on
 * purpose: a row shows a count, and only the row a user opens pays for
 * its versions. */
export async function artifactVersions(payload: {
  workspaceId: string;
  slug: string;
}): Promise<ArtifactVersionRow[]> {
  return await invoke("artifact_versions", { payload });
}

/** The read result (mirrors Rust `ReadOutcome`): inline content, or the
 * over-cap arm's size and honest note. Tagged by `kind`. */
export type ArtifactReadResult =
  | {
      kind: "inline";
      id: string;
      version: number;
      title: string;
      format: "html";
      content: string;
      at: number;
    }
  | {
      kind: "overCap";
      id: string;
      version: number;
      size: number;
      title: string;
      note: string;
    };

export async function artifactRead(payload: {
  workspaceId: string;
  slug: string;
  version?: number;
}): Promise<ArtifactReadResult> {
  return await invoke("artifact_read", { payload });
}

/** The delete result (mirrors Rust `DeleteOutcome`): when nothing was
 * there, `deleted: false` with the counts it would have had. */
export interface ArtifactDeleteResult {
  id: string;
  deleted: boolean;
  versionCount: number | null;
  createdAt: number | null;
}

export async function artifactDelete(payload: ArtifactWriter & {
  workspaceId: string;
  slug: string;
  /** Refuse unless the id still names this incarnation — for a caller
   * acting on an answer about a row it showed. The store compares under
   * the same guard as the removal, which a caller cannot do. Omitted by
   * an agent, whose delete is an instruction about a name. */
  expectedGeneration?: string;
}): Promise<ArtifactDeleteResult> {
  return await invoke("artifact_delete", { payload });
}

/** The notification router's identifier-only URL entry (B10): no token
 * in hand — the server resolves via the ws scan. Dead artifact →
 * `url: null` (the router falls back to the index). */
export async function artifactResolveUrls(
  payload: { workspaceId: string },
  slug: string,
): Promise<{ url: string | null; indexUrl: string }> {
  return await invoke("artifact_resolve_urls", { payload, slug });
}
