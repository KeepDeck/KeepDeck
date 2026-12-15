import { isObjectLike, isOneOf } from "../../domain/json";
import type { MemberAsker, MemberLanding } from "../../domain/lifecycle";

/**
 * The landing a member's draft carries, read the way every persisted shape
 * is read — or null: a draft written before landings were, or one whose
 * landing does not read, lands quietly, as an agent's does. A landing is the
 * view's, not the row's: one that does not read costs the member nothing.
 * The member it stands after is carried as the draft holds it, a string:
 * the arrangement's door reads it as a pane's id. A landing written before
 * it was, or one whose `after` is no string, names none here; one whose
 * `after` is no pane's id names none there — either way the member stands
 * by the arrangement's own rule.
 */
export function landingOf(draft: unknown): MemberLanding | null {
  if (!isObjectLike(draft) || !isObjectLike(draft.landing)) return null;
  const { asker, after } = draft.landing;
  if (!isOneOf<MemberAsker>(["user", "agent"], asker)) return null;
  return typeof after === "string" ? { asker, after } : { asker };
}
