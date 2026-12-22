import type { UsageComparison } from "../../ipc/generated/usage/UsageComparison";
import type { UsageMeasure } from "../../ipc/generated/usage/UsageMeasure";
import type { UsagePeriod } from "../../ipc/generated/usage/UsagePeriod";
import { changeView, type ChangeView } from "./statsMeasures";
import { periodPhrase } from "./statsPeriods";

/** A figure against the time before, or why it is not compared. */
export interface ComparedView {
  change: ChangeView | null;
  caption: string;
}

export function comparisonView(comparison: UsageComparison, span: UsagePeriod, measure: UsageMeasure): ComparedView {
  switch (comparison.kind) {
    case "changed":
      return { change: changeView(comparison.by, measure), caption: span.kind === "today" ? "vs yesterday at this time" : `vs the ${lengthOf(span)} before` };
    case "noUsage":
      return { change: null, caption: noUsageWords(span) };
    case "noPriorPeriod":
      return { change: null, caption: "all recorded usage" };
    case "ledgerTooYoung":
      return { change: null, caption: `no full ${lengthOf(span)} before to compare with` };
    case "nothingBefore":
    case "tooMuchUnpriced":
      return { change: null, caption: "no comparable period before" };
  }
}

export function noUsageWords(span: UsagePeriod): string {
  return `no usage ${periodPhrase(span)}`;
}

/** The same as a line of its own, in place of what would show the usage. */
export function noUsageLine(span: UsagePeriod): string {
  return noUsageWords(span).replace(/^n/, "N");
}

function lengthOf(span: UsagePeriod): string {
  switch (span.kind) {
    case "today":
      return "day";
    case "last":
      return `${span.days} days`;
    case "week":
      return "week";
    case "weeks":
      return `${span.count} weeks`;
    case "all":
      return "period";
  }
}
