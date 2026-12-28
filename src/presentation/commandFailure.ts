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
  version: "Could not read this version. Check the ID and version in artifact.list or omit the version for the latest.",
  publish: "Could not confirm publication. Check artifact.list before retrying.",
  path: "Could not confirm publication. Check artifact.list and make sure the file is inside the pane's working directory.",
} as const;
