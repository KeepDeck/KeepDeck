import type { GitName, GitRangeChoice, GitReference, GitSearch, GitTagFrom, GitTagRange, GitTagRef } from "@keepdeck/plugin-api";
import { gitName } from "./names";
import type { Entry } from "./navigationModel";

type CommitTag = GitReference & { commit: string };

export function tagRef({ name, oid }: GitReference): GitTagRef {
  return { name, oid };
}

function sameName(a: GitName, b: GitName) {
  return a === b || (typeof a !== "string" && typeof b !== "string"
    && a.bytes.length === b.bytes.length && a.bytes.every((byte, i) => byte === b.bytes[i]));
}

function sameTag(a: GitTagRef, b: GitTagRef) {
  return a.oid === b.oid && sameName(a.name, b.name);
}

export function sameTagRange(a: GitTagRange, b: GitTagRange) {
  return sameTag(a.to, b.to) && (a.from === null ? b.from === null : !!b.from && sameTag(a.from, b.from));
}

function commitTag(entry: Entry): entry is Entry & { item: CommitTag } {
  return entry.group === "tags" && "commit" in entry.item && !!entry.item.commit;
}

export function resolveTagRange(tags: readonly Entry[], range: GitTagRange):
  { to: CommitTag; from: CommitTag | null } | undefined {
  function resolve(tag: GitTagRef) {
    for (const entry of tags) {
      if (commitTag(entry) && sameTag(entry.item, tag)) return entry.item;
    }
  }
  const to = resolve(range.to);
  if (!to) return;
  if (range.from === null) return { to, from: null };
  const from = resolve(range.from);
  if (from) return { to, from };
}

export interface TagComparison {
  range: GitTagRange;
  target: string;
  choice?: Extract<GitRangeChoice, { kind: "direct" }>;
}

// The request pins direct tag objects. Only the matching snapshot can
// supply the peeled commits for navigation and the file comparison.
export function confirmTagRange(tags: readonly Entry[], query: Extract<GitSearch, { kind: "tagRange" }>,
  range: GitTagRange): TagComparison | undefined {
  if (!sameTag(query.to, range.to)) return;
  if (query.from.kind === "start" && range.from !== null) return;
  if (query.from.kind === "tag" && (!range.from || !sameTag(query.from.tag, range.from))) return;
  const resolved = resolveTagRange(tags, range);
  if (!resolved) return;
  const target = resolved.to.commit;
  if (!resolved.from) return { range, target };
  const left = resolved.from.commit;
  // An alias at the tip is a valid explicit choice but never a strict ancestor.
  if (query.from.kind === "auto" && left === target) return;
  return { range, target, choice: { kind: "direct", left, right: target } };
}

export function tagLabel(tag: GitTagRef) {
  return gitName(tag.name).replace(/^refs\/tags\//, "");
}

function startTagLabel(name: string) {
  return name === "Auto" || name === "Beginning" ? "Tag · " + name : name;
}

export function startLabel(to: GitTagRef, from: GitTagFrom, range?: GitTagRange) {
  if (from.kind === "tag") return startTagLabel(tagLabel(from.tag));
  if (from.kind === "start") return "Beginning";
  if (!range || !sameTag(to, range.to)) return "Auto";
  return (range.from ? startTagLabel(tagLabel(range.from)) : "Beginning") + " · Auto";
}

export interface TagChoice {
  key: string;
  label: string;
  value: GitTagFrom;
  selected: boolean;
}

export function tagChoices(tags: readonly Entry[], to: GitTagRef, from: GitTagFrom) {
  const choices: TagChoice[] = [
    { key: "auto", label: "Auto", value: { kind: "auto" }, selected: from.kind === "auto" },
    { key: "start", label: "Beginning", value: { kind: "start" }, selected: from.kind === "start" },
  ];
  for (const entry of tags) {
    if (!commitTag(entry) || sameName(entry.item.name, to.name)) continue;
    const tag = tagRef(entry.item);
    choices.push({ key: entry.key, label: startTagLabel(entry.label), value: { kind: "tag", tag },
      selected: from.kind === "tag" && sameTag(tag, from.tag) });
  }
  return choices;
}
