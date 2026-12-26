import type { UsageRepairRow } from "../../ipc/generated/usage/UsageRepairRow";
import type { UsageRepairs } from "../../ipc/generated/usage/UsageRepairs";

/** Half past two in the afternoon, by the reader's clock. */
export const HALF_PAST_TWO = new Date(2026, 6, 20, 14, 30).getTime();

/** 1.5k tokens of a session that were counted twice, in a bucket of 3.5k. */
export function repairRow(over: Partial<UsageRepairRow> = {}): UsageRepairRow {
  return {
    session: { agent: "claude", id: "0a1b2c3d-1111-2222-3333-444455556666" },
    model: "anthropic/claude-opus-5-6",
    modelName: "Claude Opus 5.6",
    quarter: HALF_PAST_TWO / 900_000,
    start: HALF_PAST_TWO,
    end: HALF_PAST_TWO + 900_000,
    tokens: { output: 500, cacheRead: 1_000 },
    costUsd: 0.25,
    run: { firstAt: HALF_PAST_TWO - 1, lastAt: HALF_PAST_TWO, calls: 12 },
    booked: { input: 100, output: 900, cacheRead: 2_500 },
    place: { workspaceId: "ws-1", workspaceName: "Docs", workspaceCwd: "/docs", paneId: "pane-1", paneName: "claude" },
    ...over,
  };
}

export function repairsOf(over: Partial<UsageRepairs> = {}): UsageRepairs {
  return { checking: false, offered: [], decided: [], unchecked: [], ...over };
}
