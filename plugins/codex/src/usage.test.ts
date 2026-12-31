import { describe, expect, it } from "vitest";
import { CARRIED_RECORD } from "@keepdeck/plugin-api";
import { present, watchMatches, watchProject } from "@keepdeck/plugin-api/testing";
import { codexModel } from "./reportedModel";
import {
  codexUsageWatches,
  normalizeCodexRateLimits,
  normalizeCodexRollout,
} from "./usage";

const AT = 1_738_400_000_000;

/**
 * One raw rollout line, put through the watches codex actually DECLARES.
 *
 * The declaration and the normalizer are one answer in two halves, and a
 * test that hand-built the carried record would let them drift: a `keep`
 * that stopped naming a field reads as a number that quietly went missing,
 * never as a failure.
 */
function tailed(
  line: Record<string, unknown>,
  context?: Record<string, unknown>,
  sourceAt = "2026-11-01T20:34:10.756Z",
) {
  const watch = codexUsageWatches.find(
    (candidate) => !candidate.context && watchMatches(candidate, line),
  );
  if (!watch) throw new Error("no declared watch carries this record");
  // The context the host would have attached: the latest turn_context, put
  // through ITS watch too.
  const contextWatch = codexUsageWatches.find((candidate) => candidate.context);
  return {
    agent: "codex",
    sourceAt,
    event: {
      type: CARRIED_RECORD,
      record: watchProject(watch, line),
      lane: watch.lane,
      ...(context && contextWatch ? { context: watchProject(contextWatch, context) } : {}),
    },
  };
}

/** A live codex 0.166.0 record: one response's usage, its input counting
 * the cached prefix. */
const USAGE_RECORD = {
  timestamp: "2026-11-01T20:34:10.756Z",
  ordinal: 16,
  type: "token_usage_record",
  payload: {
    thread_id: "01a198d1-c511-72e2-9c28-30022bcce0ed",
    turn_id: "01a198d1-c760-71b3-8976-2be988d8060e",
    response_id: "resp_01a60be2",
    usage: {
      input_tokens: 14_316,
      cached_input_tokens: 12_160,
      cache_write_input_tokens: 0,
      output_tokens: 74,
      reasoning_output_tokens: 10,
      total_tokens: 14_390,
    },
    turn_token_usage: { input_tokens: 14_316 },
    thread_token_usage: { input_tokens: 14_316 },
  },
};

const TURN_CONTEXT = {
  type: "turn_context",
  payload: { model: "gpt-6.1-terra", effort: "xhigh", cwd: "/x" },
};

/** A real 0.144.5 record carrying both pane context and a weekly limit. */
const TOKEN_COUNT = {
  type: "event_msg",
  payload: {
    type: "token_count",
    info: {
      total_token_usage: {
        input_tokens: 56_156_584,
        cached_input_tokens: 54_351_616,
        output_tokens: 230_298,
        reasoning_output_tokens: 101_010,
        total_tokens: 56_386_882,
      },
      last_token_usage: {
        input_tokens: 171_784,
        cached_input_tokens: 169_728,
        output_tokens: 63,
        reasoning_output_tokens: 17,
        total_tokens: 171_847,
      },
      model_context_window: 258_400,
    },
    rate_limits: {
      limit_id: "codex",
      primary: { used_percent: 75.0, window_minutes: 10_080, resets_at: 1_784_834_810 },
      secondary: null,
      plan_type: "plus",
    },
  },
};

describe("normalizeCodexRollout", () => {
  it("carries only context from token_count even when a session still reports account limits", () => {
    const carried = tailed(TOKEN_COUNT);
    expect(carried.event.record).toEqual({
      "payload.type": "token_count",
      "payload.info.model_context_window": 258_400,
      "payload.info.last_token_usage.total_tokens": 171_847,
    });
    const result = normalizeCodexRollout(carried, AT);
    expect(result?.account).toBeNull();
    // The pane's live state only: its running totals are no spend — a fork
    // copies them, an overflow resets them.
    expect(result?.pane).toEqual({
      agent: "codex",
      context: {
        usedPct: 65,
        usedTokens: 171_847,
        windowTokens: 258_400,
      },
      reportedAt: AT,
    });
    expect(result?.calls).toBeUndefined();
  });

  it("books a response's usage as one call, its input without the cached prefix", () => {
    const result = normalizeCodexRollout(tailed(USAGE_RECORD, TURN_CONTEXT), AT);
    expect(result).toEqual({
      account: null,
      pane: null,
      calls: [
        {
          id: "resp_01a60be2",
          at: Date.parse("2026-11-01T20:34:10.756Z"),
          provider: "openai",
          model: "gpt-6.1-terra",
          tokens: { input: 2_156, cacheRead: 12_160, cacheWrite: 0, output: 74, reasoning: 10 },
        },
      ],
    });
  });

  it("books no call before a turn names its model, or without a time", () => {
    expect(normalizeCodexRollout(tailed(USAGE_RECORD), AT)?.calls).toEqual([]);
    const timeless = { ...tailed(USAGE_RECORD, TURN_CONTEXT), sourceAt: undefined };
    expect(normalizeCodexRollout(timeless, AT)?.calls).toEqual([]);
  });

  it("names a spawned subagent thread as a link, never its prompt", () => {
    const spawned = {
      type: "event_msg",
      payload: {
        type: "collab_agent_spawn_end",
        new_thread_id: "019d452f-8821",
        prompt: "SECRET TASK",
        status: "pending_init",
      },
    };
    const carried = tailed(spawned);
    expect(JSON.stringify(carried)).not.toContain("SECRET");
    expect(normalizeCodexRollout(carried, AT)).toEqual({
      account: null,
      pane: null,
      links: ["019d452f-8821"],
    });
  });

  it("matches the Codex status line after excluding its fixed baseline", () => {
    const screenshot = structuredClone(TOKEN_COUNT);
    screenshot.payload.info.last_token_usage = {
      input_tokens: 37_179,
      cached_input_tokens: 11_008,
      output_tokens: 517,
      reasoning_output_tokens: 226,
      total_tokens: 37_696,
    };

    expect(normalizeCodexRollout(tailed(screenshot), AT)?.pane?.context).toEqual({
      usedPct: 10,
      usedTokens: 37_696,
      windowTokens: 258_400,
    });
  });

  it("reports no user-controlled usage inside the baseline and clamps overflow", () => {
    const reportAt = (totalTokens: number) => {
      const sample = structuredClone(TOKEN_COUNT);
      sample.payload.info.last_token_usage.total_tokens = totalTokens;
      return normalizeCodexRollout(tailed(sample), AT)?.pane?.context?.usedPct;
    };

    expect(reportAt(12_000)).toBe(0);
    expect(reportAt(300_000)).toBe(100);
  });

  it("keeps the last call's size when the window limit is unknown", () => {
    const sample = structuredClone(TOKEN_COUNT);
    const { model_context_window: _window, ...info } = sample.payload.info;
    const event = { ...sample, payload: { ...sample.payload, info } };
    expect(normalizeCodexRollout(tailed(event), AT)?.pane?.context).toEqual({ usedTokens: 171_847 });
  });

  it("reports the pane alone when an early token count has no context yet", () => {
    const early = { ...TOKEN_COUNT, payload: { ...TOKEN_COUNT.payload, info: null } };
    const result = normalizeCodexRollout(tailed(early), AT);
    expect(result?.account).toBeNull();
    expect(result?.pane).toEqual({ agent: "codex", reportedAt: AT });
  });

  it("declares turn_context as the calls' context, carrying only the model", () => {
    const watch = codexUsageWatches.find((candidate) => watchMatches(candidate, TURN_CONTEXT));
    expect(watch).toMatchObject({ lane: "calls", context: true });
    expect(watchProject(present(watch, "the turn_context watch"), TURN_CONTEXT)).toEqual({
      "payload.model": "gpt-6.1-terra",
    });
  });

  it("leaves what a conversation runs on to the model's reader", () => {
    const said = { agent: "codex", threadId: "t-1", model: "gpt-6.1-sol", effort: "high" };
    expect(normalizeCodexRollout(said, AT)).toBeNull();
    expect(codexModel.normalize(said)).toStrictEqual({ sessionId: "t-1", choice: { id: "gpt-6.1-sol", effort: "high" } });
    expect(codexModel.normalize({ ...said, effort: null })).toStrictEqual({ sessionId: "t-1", choice: { id: "gpt-6.1-sol" } });
    expect(codexModel.normalize({ ...said, model: null })).toBeNull();
    expect(codexModel.normalize(tailed(USAGE_RECORD, TURN_CONTEXT))).toBeNull();
  });

  it("returns null for unrecognizable events", () => {
    expect(normalizeCodexRollout({ agent: "codex" }, AT)).toBeNull();
    expect(
      normalizeCodexRollout({ agent: "codex", event: { type: "agent_message" } }, AT),
    ).toBeNull();
  });
});

describe("normalizeCodexRateLimits", () => {
  it("maps the current generated app-server response", () => {
    const result = normalizeCodexRateLimits(
      JSON.stringify({
        rateLimits: {
          limitId: "codex",
          primary: {
            usedPercent: 51,
            windowDurationMins: 10_080,
            resetsAt: 1_785_004_593,
          },
          secondary: {
            usedPercent: 12.5,
            windowDurationMins: 300,
            resetsAt: null,
          },
          individualLimit: null,
        },
        rateLimitsByLimitId: null,
        rateLimitResetCredits: null,
      }),
      AT,
    );
    expect(result).toEqual({
      kind: "reported",
      reportedAt: AT,
      sourcePaneId: "",
      windows: [
        {
          usedPct: 51,
          windowMinutes: 10_080,
          resetsAt: 1_785_004_593_000,
          meter: "codex/primary",
        },
        { usedPct: 12.5, windowMinutes: 300, resetsAt: null, meter: "codex/secondary" },
      ],
    });
  });

  it("uses the Codex bucket and rejects conflicts with its declared identity", () => {
    const bucket = (limitId: string | undefined, usedPercent: number) => ({
      ...(limitId === undefined ? {} : { limitId }),
      primary: { usedPercent, windowDurationMins: 300 },
      secondary: null,
      individualLimit: null,
    });
    const usedOf = (body: unknown) => {
      const result = normalizeCodexRateLimits(JSON.stringify(body), AT);
      return result?.kind === "reported" ? result.windows.map((window) => [window.meter, window.usedPct]) : result;
    };
    // The map's own codex entry over the compatibility view.
    expect(usedOf({ rateLimits: bucket("codex", 1), rateLimitsByLimitId: { codex: bucket("codex", 2), codex_bengalfox: bucket("codex_bengalfox", 3) } })).toEqual([
      ["codex/primary", 2],
    ]);
    // An older answer names no bucket: codex's own.
    expect(usedOf({ rateLimits: bucket(undefined, 4) })).toEqual([["codex/primary", 4]]);
    expect(usedOf({ rateLimits: bucket(" Codex ", 4) })).toEqual([["codex/primary", 4]]);
    // A named map must agree with the bucket it carries. The compatibility
    // view cannot repair a missing or damaged map entry.
    for (const map of [{ other: bucket("other", 2) }, { codex: bucket("other", 2) }, { codex: null }, "bad"]) {
      expect(usedOf({ rateLimitsByLimitId: map, rateLimits: bucket("codex", 1) })).toBeNull();
    }
    // Another bucket alone is no claim on codex's limits.
    expect(usedOf({ rateLimits: bucket("codex_bengalfox", 5) })).toBeNull();
    expect(usedOf({ rateLimitsByLimitId: { codex_bengalfox: bucket("codex_bengalfox", 6) } })).toBeNull();
  });

  it("falls back to a multi-bucket codex snapshot and the older duration name", () => {
    const result = normalizeCodexRateLimits(
      JSON.stringify({
        rateLimitsByLimitId: {
          other: { primary: { usedPercent: 3, windowDurationMins: 60 } },
          codex: {
            primary: {
              usedPercent: 140,
              windowMinutes: 300,
              resetsAt: 1_785_000_000,
            },
            secondary: null,
            individualLimit: null,
          },
        },
      }),
      AT,
    );
    expect(result?.kind).toBe("reported");
    if (result?.kind !== "reported") throw new Error("expected reported limits");
    expect(result.windows).toEqual([
      { usedPct: 100, windowMinutes: 300, resetsAt: 1_785_000_000_000, meter: "codex/primary" },
    ]);
  });

  it("reads a pre-spend-control snapshot with the complete rolling pair", () => {
    // The 0.136 schema has no individualLimit, even on a full read.
    const snapshot = {
      limitId: "codex", limitName: null, credits: null, planType: "plus", rateLimitReachedType: null,
      primary: { usedPercent: 20, windowDurationMins: 10_080 }, secondary: null,
    };
    const response = { rateLimits: snapshot, rateLimitsByLimitId: { codex: snapshot } };
    expect(normalizeCodexRateLimits(JSON.stringify(response), AT)).toEqual({
      kind: "reported", reportedAt: AT, sourcePaneId: "",
      windows: [{ meter: "codex/primary", usedPct: 20, windowMinutes: 10_080, resetsAt: null }],
    });
    // Once the envelope declares reset credits it also declares spend controls.
    expect(normalizeCodexRateLimits(JSON.stringify({ ...response, rateLimitResetCredits: null }), AT)).toBeNull();
  });

  it("rejects the entire snapshot when a sibling of a valid window is missing or unreadable", () => {
    const week = { usedPercent: 2, windowDurationMins: 10_080 };
    const snapshot = { primary: week, secondary: null, individualLimit: null };
    for (const fields of [
      { primary: undefined, secondary: week }, { secondary: undefined }, { individualLimit: undefined },
      { primary: { usedPercent: "51" }, secondary: week },
      { secondary: { usedPercent: 30, windowDurationMins: "hour" } },
      { secondary: { usedPercent: 30, resetsAt: "yesterday" } },
      { secondary: { usedPercent: 30, windowDurationMins: 0 } },
      { individualLimit: { limit: "oops", remainingPercent: 50 } },
      { individualLimit: { limit: "100", used: "oops", remainingPercent: 50 } },
      { individualLimit: { limit: "100", used: "55", resetsAt: "yesterday" } },
      { individualLimit: { limit: "-1" } }, { individualLimit: {} }, { limitId: 123 },
    ]) {
      const body = JSON.stringify({ rateLimits: { ...snapshot, ...fields } });
      expect(normalizeCodexRateLimits(body, AT), body).toBeNull();
    }
  });

  it("keeps both weekly meters when the account reports them together", () => {
    const primary = { usedPercent: 2, windowDurationMins: 10_080, resetsAt: 1_785_004_593 };
    const body = JSON.stringify({ rateLimits: { primary, secondary: { ...primary, usedPercent: 35 }, individualLimit: null } });
    expect(normalizeCodexRateLimits(body, AT)).toMatchObject({
      windows: [{ meter: "codex/primary", usedPct: 2 }, { meter: "codex/secondary", usedPct: 35 }],
    });
  });

  it.each([
    { primary: { usedPercent: -1 }, secondary: null, individualLimit: null },
    { primary: null, secondary: null, individualLimit: { limit: "0x0" } },
    { primary: null, secondary: null, individualLimit: { limit: "100", used: "0b10" } },
    { primary: null, secondary: null, individualLimit: { limit: "100", used: "25", resetsAt: " " } },
  ])("returns no report for invalid numbers in %j", (rateLimits) => {
    expect(normalizeCodexRateLimits(JSON.stringify({ rateLimits }), AT)).toBeNull();
  });

  it("accepts spend above a positive decimal allowance", () => {
    const rateLimits = { primary: null, secondary: null, individualLimit: { limit: "10.00", used: "12.5" } };
    expect(normalizeCodexRateLimits(JSON.stringify({ rateLimits }), AT)).toMatchObject({
      windows: [{ meter: "codex/individualLimit", usedPct: 100 }],
    });
  });

  it("quietly rejects unsupported, malformed and windowless responses", () => {
    expect(normalizeCodexRateLimits("not json", AT)).toBeNull();
    expect(normalizeCodexRateLimits("{}", AT)).toBeNull();
    expect(
      normalizeCodexRateLimits(
        JSON.stringify({ rateLimits: { primary: { usedPercent: "51" } } }),
        AT,
      ),
    ).toBeNull();
  });

  it("reads a business plan's credit allowance when the rolling windows are null", () => {
    // The exact payload a live `codex app-server` (0.145.0) returns for a
    // business account: primary/secondary — the only fields read before —
    // are null, and the quota is a monthly allowance in individualLimit,
    // with the counts as JSON STRINGS. This poll is such an account's sole
    // source (its on-disk rollout events carry nulls too), so a null here
    // was a permanently blank limits panel.
    const result = normalizeCodexRateLimits(
      JSON.stringify({
        rateLimits: {
          limitId: "codex",
          primary: null,
          secondary: null,
          credits: { hasCredits: false, unlimited: false, balance: null },
          individualLimit: {
            limit: "16000",
            used: "5532.926625013351",
            remainingPercent: 65,
            resetsAt: 1_785_542_401,
          },
          spendControlReached: false,
          planType: "business",
          rateLimitReachedType: null,
        },
      }),
      AT,
    );
    expect(result).toEqual({
      kind: "reported",
      reportedAt: AT,
      sourcePaneId: "",
      windows: [
        {
          // From the counts (5532.93 / 16000), not the integer-rounded
          // remainingPercent, to hundredths. No scope: this is the
          // account's only limit, and a scope would hide it from the chip.
          usedPct: 34.58,
          // A month on the UTC calendar: the reset is Aug 1, 00:00:01 UTC,
          // so the period began on Jul 1 at the same instant — 31 days.
          resetsAt: 1_785_542_401_000,
          windowMinutes: 43_200,
          startsAt: Date.parse("2026-07-01T00:00:01Z"),
          meter: "codex/individualLimit",
        },
      ],
    });
  });

  it("falls back to remainingPercent when the allowance counts are absent", () => {
    const result = normalizeCodexRateLimits(
      JSON.stringify({
        rateLimits: {
          primary: null,
          secondary: null,
          individualLimit: { remainingPercent: 65, resetsAt: 1_785_542_401 },
        },
      }),
      AT,
    );
    expect(result?.kind).toBe("reported");
    if (result?.kind !== "reported") throw new Error("expected reported limits");
    expect(result.windows).toEqual([
      {
        usedPct: 35,
        resetsAt: 1_785_542_401_000,
        windowMinutes: 43_200,
        startsAt: Date.parse("2026-07-01T00:00:01Z"),
        meter: "codex/individualLimit",
      },
    ]);
  });

  it("states no start for a month whose reset it was not told", () => {
    const result = normalizeCodexRateLimits(
      JSON.stringify({
        rateLimits: { primary: null, secondary: null, individualLimit: { limit: "100", used: "50" } },
      }),
      AT,
    );
    if (result?.kind !== "reported") throw new Error("expected reported limits");
    expect(result.windows).toEqual([{ usedPct: 50, resetsAt: null, windowMinutes: 43_200, meter: "codex/individualLimit" }]);
  });

  it("claims no windows for an uncapped account, rather than 0% of nothing forever", () => {
    // codex's own shape for a member with no spend cap: the limit is the
    // word, and the 100% remaining beside it is no reading of a ceiling.
    // A claim, not silence: it must replace a cap reported before.
    expect(
      normalizeCodexRateLimits(
        JSON.stringify({
          rateLimits: {
            primary: null,
            secondary: null,
            individualLimit: { limit: "unlimited", used: "120.5", remainingPercent: 100, resetsAt: 1_785_542_401 },
          },
        }),
        AT,
      ),
    ).toEqual({ kind: "reported", reportedAt: AT, sourcePaneId: "", windows: [] });
  });

  it("claims no windows when a full read names every limit null, and only then", () => {
    // A lifted cap: codex reports the allowance null beside the null rolling
    // windows. A claim, so it clears the month reported before.
    const read = (rateLimits: Record<string, unknown>) =>
      normalizeCodexRateLimits(JSON.stringify({ rateLimits }), AT);
    expect(read({ primary: null, secondary: null, individualLimit: null })).toEqual({
      kind: "reported",
      reportedAt: AT,
      sourcePaneId: "",
      windows: [],
    });
    // An older codex that does not know the allowance says nothing of it.
    expect(read({ primary: null, secondary: null })).toBeNull();
    // A window it cannot read is not a window it denies.
    expect(read({ primary: { usedPercent: "most" }, secondary: null, individualLimit: null })).toBeNull();
  });

  it("reports every limit the account has: rolling windows and the allowance beside them", () => {
    // Codex's own client test carries a rolling window and an individual
    // limit in one snapshot: each is a limit of its own, and each is shown.
    const read = (individualLimit: unknown) =>
      normalizeCodexRateLimits(
        JSON.stringify({
          rateLimits: {
            primary: { usedPercent: 51, windowDurationMins: 10_080 },
            secondary: null,
            individualLimit,
          },
        }),
        AT,
      );
    const week = { usedPct: 51, windowMinutes: 10_080, resetsAt: null, meter: "codex/primary" };
    expect(read({ limit: "100", used: "50", resetsAt: 1_785_542_401 })).toEqual({
      kind: "reported",
      reportedAt: AT,
      sourcePaneId: "",
      windows: [
        week,
        { usedPct: 50, windowMinutes: 43_200, resetsAt: 1_785_542_401_000, startsAt: Date.parse("2026-07-01T00:00:01Z"), meter: "codex/individualLimit" },
      ],
    });
    // An uncapped member keeps the windows it has; only the cap is absent.
    expect(read({ limit: "unlimited", used: "120.5", remainingPercent: 100 })).toEqual({
      kind: "reported",
      reportedAt: AT,
      sourcePaneId: "",
      windows: [week],
    });
  });

  it("accepts a zero cap without inventing a percentage or holding the previous budget", () => {
    const individualLimit = { limit: "0.00", used: "12", remainingPercent: 0 };
    const read = (primary: unknown) =>
      normalizeCodexRateLimits(JSON.stringify({ rateLimits: { primary, secondary: null, individualLimit } }), AT);
    expect(read(null)).toEqual({ kind: "reported", reportedAt: AT, sourcePaneId: "", windows: [] });
    expect(read({ usedPercent: 5, windowDurationMins: 10_080 })).toMatchObject({
      windows: [{ meter: "codex/primary", usedPct: 5 }],
    });
  });
});
