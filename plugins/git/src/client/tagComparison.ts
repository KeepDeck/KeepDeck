import type { GitName, GitReference, GitTagFrom, GitTagRange, GitTagRef } from "@keepdeck/plugin-api";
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
  if (!range.from) return { to, from: null };
  const from = resolve(range.from);
  if (from) return { to, from };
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
