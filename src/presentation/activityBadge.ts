import type { PaneActivity } from "../domain/status";

/** The tone a surface renders an activity in — a closed set so the CSS
 * ladder is exhaustive and a new state is a compile error at the view. */
export type ActivityTone = "started" | "ready" | "working" | "waiting" | "done" | "failed";

/** Everything a view shows for one activity — settled here so the view
 * renders and nothing else ([`rule/no-logic-in-views`]). */
export interface ActivityBadge {
  tone: ActivityTone;
  /** Header/tooltip text, capitalized. */
  label: string;
  /** The same fact as prose for a notification body ("Claude 1 — needs
   * approval"): casing settled HERE, because lowercasing the label would
   * mangle a CLI's own error identifier ("failed: quotacliff"). */
  sentence: string;
  /** Tooltip prose beyond the label, when the state carries any. */
  detail?: string;
  /** The instant the badge ages from — "· 12m ago" in the tooltip. */
  at: number;
}

/** The failure codes every agent's normalizer may report in the shared
 * vocabulary — the host words these. A code of one CLI's own is worded by
 * that agent's plugin (`presentation.failureLabels`), or shown raw. */
const SHARED_FAILURE_LABELS: Readonly<Record<string, string>> = {
  usage_limit_exceeded: "Usage limit reached",
  rate_limit: "Rate limited",
  ProviderAuthError: "Authentication failed",
  APIError: "Turn failed",
  provider_error: "Turn failed",
  overloaded: "Provider overloaded",
  authentication_failed: "Authentication failed",
  unknown: "Turn failed",
};

const SUGGESTIONS: Readonly<Record<string, string>> = {
  usage_limit_exceeded: "Check your usage limit.",
  rate_limit: "Try again later.",
  overloaded: "Try again later.",
  authentication_failed: "Check your sign-in.",
  ProviderAuthError: "Check your sign-in.",
  billing_error: "Check your billing settings.",
  model_not_found: "Check the selected model.",
};

function word(words: Readonly<Record<string, string>> | undefined, code: string): string | undefined {
  return words && Object.prototype.hasOwnProperty.call(words, code) ? words[code] : undefined;
}

/** One badge per activity. Pure — the view calls it and renders.
 * `failureLabels` are the pane's agent's own words for its failure codes. */
export function activityBadge(
  activity: PaneActivity,
  failureLabels: Readonly<Record<string, string>> | undefined,
): ActivityBadge {
  switch (activity.state) {
    case "started":
      return {
        tone: "started",
        label: "Started",
        sentence: "started",
        at: activity.since,
      };
    case "ready":
      return {
        tone: "ready",
        label: "Ready",
        sentence: "ready",
        at: activity.since,
      };
    case "working":
      return {
        tone: "working",
        label: "Working",
        sentence: "working",
        at: activity.since,
      };
    case "waiting": {
      const label =
        activity.reason === "permission" ? "Needs approval" : "Needs your input";
      return {
        tone: "waiting",
        label,
        sentence: label.toLowerCase(),
        at: activity.since,
      };
    }
    case "done":
      return activity.interrupted
        ? {
            tone: "done",
            label: "Interrupted",
            sentence: "interrupted",
            at: activity.at,
          }
        : {
            tone: "done",
            label: "Done",
            sentence: "finished",
            at: activity.at,
          };
    case "failed": {
      const original = activity.providerCode ?? activity.error;
      const code = activity.httpStatus === 429 && original !== "usage_limit_exceeded" ? "rate_limit" : original;
      const known = word(SHARED_FAILURE_LABELS, code) ?? word(failureLabels, code);
      const suggestion = known && word(SUGGESTIONS, code);
      const detail = [suggestion, activity.detail].filter(Boolean).join(" ");
      return {
        tone: "failed",
        label: known ?? `Failed: ${original}`,
        // A known label lowercases safely (it is our own prose); a raw CLI
        // identifier keeps its casing.
        sentence: known ? known.toLowerCase() : `failed: ${original}`,
        ...(detail ? { detail } : {}),
        at: activity.at,
      };
    }
  }
}
