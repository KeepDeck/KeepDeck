import type { ArtifactFailure } from "../ipc/generated/artifacts/ArtifactFailure";

/** A refusal deliberately written for the caller. Never construct one from
 * a caught exception, a transport error or the contents of a draft. */
export class CommandRefusal extends Error {}

export const commandFailed = "The command failed. Check its effect before retrying.";
export const unknownCommand = "Unknown command.";
export const toolAccessDenied = "This tool is unavailable for this request.";
export const unknownArgument = "Unknown argument. Check the command's argument names.";

export const artifactFailure = {
  format: "Unknown format. Artifacts are HTML pages.",
  read: "Could not read the artifact. Check the ID in artifact.list.",
  invalidVersion: "Use a positive whole version number or omit it for the latest.",
  version: "Could not read this version. Check the ID and version in artifact.list or omit the version for the latest.",
  publish: "Could not confirm publication. Check artifact.list before retrying.",
  path: "Could not confirm publication. Check artifact.list and make sure the file is inside the pane's working directory.",
} as const;

const refusalText = new Map<string, string | undefined>(Object.entries({
  "artifact-missing": "Artifact not found in this workspace. Check the ID in artifact.list.",
  "version-missing": "This artifact has no such version. Omit the version to read the latest.",
  "version-file-missing": "The artifact version exists, but its stored file is missing.",
  "source-missing": "Source file not found. Check the path relative to the pane's working directory.",
  "source-outside": "The source file is outside the pane's working directory. Choose a file inside it.",
  "source-not-file": "The source path must point to a regular file.",
  format: "Publish an HTML page using the .html extension.",
  storage: undefined,
} satisfies Record<ArtifactFailure["kind"], string | undefined>));

/** A failed transport can reject with any value. Only use a known tag. */
export function artifactRefusal(error: unknown, fallback: string): CommandRefusal {
  const kind = typeof error === "object" && error !== null && "kind" in error ? error.kind : undefined;
  const message = typeof kind === "string" ? refusalText.get(kind) : undefined;
  return new CommandRefusal(message ?? fallback);
}
