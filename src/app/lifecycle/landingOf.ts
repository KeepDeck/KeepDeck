import { isObjectLike, isOneOf } from "../../domain/json";
import type { MemberAsker, MemberLanding } from "../../domain/lifecycle";

/**
 * The landing a member's draft carries, read the way every persisted shape
 * is read — or null: a draft written before landings were, or one whose
 * landing does not read, lands quietly, as an agent's does. A landing is the
 * view's, not the row's: one that does not read costs the member nothing.
 */
export function landingOf(draft: unknown): MemberLanding | null {
  if (!isObjectLike(draft) || !isObjectLike(draft.landing)) return null;
  const { asker } = draft.landing;
  return isOneOf<MemberAsker>(["user", "agent"], asker) ? { asker } : null;
}
