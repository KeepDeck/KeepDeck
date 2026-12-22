import { UNKNOWN_MODEL } from "../usage/format";
import type { TeamProvenance } from "../../ipc/generated/usage/TeamProvenance";
import type { UsageGroup } from "../../ipc/generated/usage/UsageGroup";

/**
 * What the groups of usage are called, where no more than the group is needed
 * for it: models, sessions, and how a team is known.
 */

/** A group's name and, when the name alone would be ambiguous, where it
 * comes from — shown quietly beside it. */
export interface GroupName {
  name: string;
  source: string | null;
}

/**
 * What to call each group of a model: the name the core gives. Two groups can
 * share one — two providers serving the same model, or one booked before
 * per-model usage under its display name — and only then does each name carry
 * its provider, else the agent that ran it last.
 */
export function groupModelNames(groups: readonly UsageGroup[]): (group: UsageGroup) => GroupName {
  const nameOf = ({ of }: UsageGroup) => (of.kind === "model" ? of.name : UNKNOWN_MODEL);
  const taken = groups.map(nameOf);
  return (group) => {
    const name = nameOf(group);
    const twin = taken.filter((other) => other === name).length > 1;
    if (!twin || (group.of.kind !== "model" && group.of.kind !== "unknownModel")) return { name, source: null };
    return { name, source: (group.of.kind === "model" ? group.of.identity.provider : null) ?? group.of.agent };
  };
}

const PROVENANCE: Record<TeamProvenance, string | null> = {
  recorded: null,
  inferred: "inferred",
  mixed: "partly inferred",
};

/** What a team says beside its workspace of how it is known: nothing when it
 * was recorded; inferred, or partly, when history supplied it. */
export function provenanceWords(provenance: TeamProvenance): string | null {
  return PROVENANCE[provenance];
}

/** A session id short enough for a table cell: an id longer than twelve
 * characters keeps its first eight and an ellipsis, a short one stays whole,
 * and a missing one says so. */
export function shortSession(sessionId: string): string {
  if (!sessionId) return "Unknown session";
  return sessionId.length > 12 ? `${sessionId.slice(0, 8)}…` : sessionId;
}
