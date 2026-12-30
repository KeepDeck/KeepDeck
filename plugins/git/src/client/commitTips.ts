export interface CommitTip {
  kind: "head" | "branch" | "tag" | "remote" | "other";
  label: string;
  current?: boolean;
  upstream?: boolean;
}

export function commitTips(tips?: CommitTip[]) {
  if (!tips?.length) return;
  const current = tips.find(tip => tip.kind === "branch" && tip.current);
  // HEAD names the checked-out branch. A detached HEAD has its own entry.
  const entries = current ? tips.filter(tip => tip.kind !== "head") : tips;
  const primary = current ?? tips.find(tip => tip.kind === "head")
    ?? tips.find(tip => tip.kind === "branch") ?? tips.find(tip => tip.upstream) ?? tips[0];
  return { entries, primary, hasTag: tips.some(tip => tip.kind === "tag") };
}

export function tipKind(tip: CommitTip) {
  switch (tip.kind) {
    case "head": return "HEAD";
    case "branch": return tip.current ? "Branch · HEAD" : "Branch";
    case "remote": return tip.upstream ? "Remote · upstream" : "Remote";
    case "tag": return "Tag";
    case "other": return "Reference";
  }
}
