/**
 * What a close is allowed to delete, from the lifecycle machine's preview of
 * it: the one reading for the dialog, whose box the person ticks, and for an
 * agent's `team.disband`, whose `deleteWorktree` means that box.
 */
import type { Consent } from "../../domain/lifecycle";
import type { Preview } from "../../ipc/generated/lifecycle/Preview";
import type { TeamTeardownOffer } from "./closingTarget";

/** A close that deletes nothing: an agent's alone, or one whose box was
 * left unticked. */
export const NOTHING: Consent = { stops: [], folders: [], tickets: [] };

/** The machine's offer, as the consent a ticked box would give. */
export function offerOf(offer: Preview): TeamTeardownOffer {
  return { stops: offer.stops, folders: offer.folders, tickets: offer.creations };
}

/** The offer frozen as the consent: all of it with the box ticked, else only
 * whom it ends. The machine checks it again, so what is gone narrows it and
 * anything it did not name is refused. */
export function consentTo({ stops, folders, tickets }: TeamTeardownOffer, deleteWorktree: boolean): Consent {
  return deleteWorktree ? { stops, folders, tickets } : { ...NOTHING, stops };
}
