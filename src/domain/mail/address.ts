/**
 * A mail address as mail's delivery shows it.
 *
 * The grammar is the roles domain's, in Rust (`address.rs`), where an
 * address is parsed and formatted together, so the address a receiver is
 * SHOWN is one the resolve READS: a teammate's seat bare, a member of
 * another team as its seat and its team's ID — never the team's name, which
 * a rename changes. Mail's delivery still formats a sender here, until it
 * moves to Rust as well; the examples Rust writes hold this to its grammar.
 */

/** The address a member of `team` is reached by from outside it — by the
 * team's id, never its name. */
export function formatAddress(role: string, team: { id: string }): string {
  return `${role}@${team.id}`;
}
