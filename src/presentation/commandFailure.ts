/** A refusal deliberately written for the caller. Never construct one from
 * a caught exception, a transport error or the contents of a draft. */
export class CommandRefusal extends Error {}

export const commandFailed = "The command failed. Check its effect before retrying.";
export const unknownCommand = "Unknown command.";
export const unknownArgument = "Unknown argument. Check the command's argument names.";
