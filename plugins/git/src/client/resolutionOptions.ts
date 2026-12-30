import type { GitConflictAction, GitDetail, GitSnapshot, GitStage } from "@keepdeck/plugin-api";

type Stages = Extract<GitDetail, { kind: "unmerged" }>;
export interface Option {
  action: GitConflictAction;
  label: string;
  effect: string;
  disabled?: boolean;
}

export function operationOptions(snapshot: GitSnapshot, conflicts: number): Option[] {
  const operation = snapshot.repository?.operation;
  const merge = operation?.kind === "merge" && operation.heads.length === 1;
  const rebase = operation?.kind === "rebase" && operation.backend === "merge" &&
    operation.head && operation.onto && snapshot.head.kind === "detached";
  const single = (operation?.kind === "cherryPick" || operation?.kind === "revert")
    && !operation.sequenced && operation.head && snapshot.repository?.stopMatch === "start" && snapshot.head.kind === "branch";
  if ((!merge && !rebase && !single) || snapshot.submodulesUnchecked) return [];
  const options: Option[] = [{
    action: { kind: "continue" }, label: "Continue", disabled: conflicts > 0 || !snapshot.repository?.resolved.length,
    effect: single ? "Commit the staged resolution. An empty result finishes without a commit."
      : merge ? "Commit the staged result and finish this merge."
      : "Use the staged result and replay the remaining commits.",
  }];
  if (rebase) options.push({
    action: { kind: "skip" }, label: "Skip",
    effect: "Discard this step and skip the current commit.",
  });
  options.push({
    action: { kind: "abort" }, label: "Abort",
    effect: single ? "Discard the unchanged conflict and restore the original files."
      : merge ? "Discard the merge result and return to the pre-merge state."
      : "Discard the rebase progress and return to the original branch.",
  });
  return options;
}

const regular = (mode: number) => mode === 0o100644 || mode === 0o100755;

export function version(stage: GitStage) {
  if (!stage.mode) return "Absent";
  const type = stage.mode === 0o160000 ? "Submodule " : stage.mode === 0o120000 ? "Link " : "";
  return type + stage.mode.toString(8) + " · " + stage.oid.slice(0, 8);
}

// An edited side can stop matching its index block while its markers
// remain in the file. Treat it as unfinished even after saving the edit.
export function hasMarkers(text: string) {
  return /^[ \t]*(?:<{7,}|>{7,}|\|{7,}|={7,})(?:[ \t]|\r?$)/m.test(text);
}

export function fileOptions(index: number, stages: Stages, markers: boolean): Option[] {
  const { base, ours, theirs, worktreeMode } = stages;
  const modes = [base.mode, ours.mode, theirs.mode].filter(Boolean);
  const links = modes.length > 0 && modes.every(mode => mode === 0o160000);
  if (!links && (!modes.every(regular) || (worktreeMode && !regular(worktreeMode)))) return [];
  const options: Option[] = [];
  if (!links && worktreeMode) options.push({
    action: { kind: "resolve", choice: "working", index }, label: "Mark resolved", disabled: markers,
    effect: "Stage the current working file as the resolution.",
  });
  if (links || worktreeMode) {
    for (const choice of ["ours", "theirs"] as const) {
      const stage = stages[choice];
      if (!stage.mode) continue;
      const label = choice === "ours" ? "Use ours" : "Use theirs";
      options.push({
        action: { kind: "resolve", choice, index }, label,
        effect: links ? "Stage submodule " + stage.oid + ". Its working directory stays unchanged."
          : "Replace the working file and stage " + choice + " (" + version(stage) + ").",
      });
    }
  }
  if (!links && (!worktreeMode || !ours.mode || !theirs.mode)) options.push({
    action: { kind: "resolve", choice: "delete", index }, label: "Delete",
    effect: worktreeMode ? "Delete the working file and stage its removal." : "Stage the deletion.",
  });
  return options;
}
