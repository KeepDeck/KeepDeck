// Written by the app's test `the_carried_owners_are_written_beside_the_lifecycle_types`. Do not edit.
import type { Owner } from "./Owner";

/** The owners whose commands the app carries in Rust: the page carries
 * the rest, and is shown only those. */
export const CARRIED = ["boards"] as const satisfies readonly Owner[];
