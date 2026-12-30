/** Command arguments are a FLAT bag of primitives, declared as data. The
 * declarative spec is deliberately minimal: enough to validate a call at the
 * registry and to project a command into an external tool schema (MCP) —
 * richer shapes would force every transport to grow with them. Declared
 * once, in the plugin contract a plugin's commands are declared by; these
 * are the host's names for them. */
import type { CommandArgs, CommandArgSpec, CommandArgType } from "@keepdeck/plugin-api";

export type { CommandArgs };
export type ArgType = CommandArgType;
export type ArgSpec = CommandArgSpec;

/** What a caller passes before it is checked: whatever a transport decoded
 * (MCP hands over JSON). The registry checks it against the specs. */
export type RawArgs = Readonly<Record<string, unknown>>;
