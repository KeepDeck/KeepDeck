import { describe, expect, it } from "vitest";
import { CARRIED_RECORD } from "@keepdeck/plugin-api";
import { watchMatches, watchProject } from "@keepdeck/plugin-api/testing";
import { parseKimiConfig } from "./config";
import { createKimiModelTable } from "./models";
import {
  kimiAgentsDirectory,
  kimiUsageWatches,
  kimiWireNormalizer,
  normalizeKimiUsages,
} from "./usage";
import { kimiModel } from "./reportedModel";

const AT = 1_784_800_000_000;

/** The normalizer of a registration whose config names one model's window. */
const models = createKimiModelTable();
models.refresh(parseKimiConfig('[models."kimi-code/k3"]\nmodel = "k3"\nmax_context_size = 262144\n'));
const normalizeKimiWire = kimiWireNormalizer(models);

/**
 * One raw wire record, put through the watch kimi actually DECLARES for
 * `lane` — and, for a call, the context the host would have attached: the
 * latest `llm.request`, through ITS watch.
 *
 * The two halves have to be tested together or not at all: a `keep` that
 * stopped naming a field the normalizer reads is invisible to a test that
 * hand-builds the carried record, and shows up only as a number that
 * quietly stopped arriving.
 */
function tailed(
  record: Record<string, unknown>,
  lane: "usage" | "calls" = "usage",
  request?: Record<string, unknown>,
) {
  const watch = kimiUsageWatches.find(
    (candidate) => candidate.lane === lane && !candidate.context && watchMatches(candidate, record),
  );
  if (!watch) throw new Error(`no declared ${lane} watch carries this record`);
  const contextWatch = kimiUsageWatches.find((candidate) => candidate.context && !candidate.name);
  return {
    agent: "kimi",
    sourceAt: record.time,
    sourceRef: { file: "/s/agents/main/wire.jsonl", offset: 120 },
    event: {
      type: CARRIED_RECORD,
      record: watchProject(watch, record),
      lane,
      ...(request && contextWatch ? { context: watchProject(contextWatch, request) } : {}),
    },
  };
}

const RECORD = {
  type: "usage.record",
  model: "kimi-code/k3",
  usage: {
    inputOther: 1200,
    output: 300,
    inputCacheRead: 40_000,
    inputCacheCreation: 900,
  },
  usageScope: "turn",
  time: AT,
};

const REQUEST = {
  type: "llm.request",
  model: "k3-256k",
  modelAlias: "kimi-code/k3-256k",
  maxTokens: 262_144,
  messages: [{ role: "user", content: "SECRET PROMPT" }],
};

describe("normalizeKimiWire", () => {
  it("reads a usage.record as the pane's context occupancy, against its model's window", () => {
    const result = normalizeKimiWire(tailed(RECORD), AT);
    expect(result).toEqual({
      account: null,
      // The request's full input IS the context occupancy; the window is
      // the one kimi's config names for the model the record ran on.
      pane: { agent: "kimi", context: { usedTokens: 42_100, windowTokens: 262_144 }, reportedAt: AT },
    });
  });

  it("reads the occupancy alone for a model the config names no window for", () => {
    const result = normalizeKimiWire(tailed({ ...RECORD, model: "kimi-code/unknown" }), AT);
    expect(result?.pane?.context).toEqual({ usedTokens: 42_100 });
  });

  it("books a usage.record as one call, its place in the wire its id", () => {
    const result = normalizeKimiWire(tailed(RECORD, "calls", REQUEST), AT);
    expect(result).toEqual({
      account: null,
      pane: null,
      calls: [
        {
          id: "/s/agents/main/wire.jsonl#120",
          at: AT,
          provider: "kimi-code",
          // The model the record itself names, by its bare id. kimi has written
          // no request since 2.6.0: in a session begun before that, the last one
          // may name another model than the call ran on.
          model: "k3",
          tokens: { input: 1200, cacheRead: 40_000, cacheWrite: 900, output: 300 },
        },
      ],
    });
  });

  /** What the model part says of each of `records` in turn, the watches walked
   * in their order as the host walks them: a record goes with the named
   * contexts held when an ordinary watch takes it. */
  function said(...records: Record<string, unknown>[]) {
    const context: Record<string, unknown> = {};
    return records.map((record) => {
      let attached: Record<string, unknown> | undefined;
      for (const watch of kimiUsageWatches) {
        if (watch.lane !== "calls" || !watchMatches(watch, record)) continue;
        if (watch.name) context[watch.name] = watchProject(watch, record);
        else if (!watch.context) attached ??= { ...context };
      }
      const carried = tailed(record, "calls");
      const report = { ...carried, session: "session_1", event: { ...carried.event, context: attached } };
      // Settings are no calls and no reading of usage.
      if (record.type !== "usage.record") expect(normalizeKimiWire(report, AT)).toBeNull();
      const answer = kimiModel.normalize(report);
      expect(answer?.sessionId ?? "session_1").toBe("session_1");
      return answer && [answer.choice.id, answer.choice.effort].filter(Boolean).join(" ");
    });
  }

  it("says what a conversation runs on as it is set, and again with a turn on that model", () => {
    const update = (set: Record<string, unknown>) => ({ type: "config.update", ...set });
    const turn = (model: string) => ({ ...RECORD, model });
    expect(
      said(
        update({ thinkingEffort: "high" }),
        { type: "profile.bind", modelAlias: "alpha", thinkingEffort: "medium" },
        update({ thinkingEffort: "low" }),
        turn("alpha"),
        update({ modelAlias: "beta", thinkingEffort: "low" }),
        turn("alpha"),
        update({ thinkingEffort: "off" }),
        { ...turn("beta"), usageScope: "session" },
        { ...turn("beta"), usageScope: "prediction" },
        update({ modelAlias: "gamma" }),
        turn("gamma"),
      ),
    ).toEqual([null, "alpha medium", "alpha low", "alpha low", "beta low", null, "beta off", null, null, "gamma", "gamma"]);
  });

  /** The model a record naming `model` is booked under, after `request`. */
  const bookedModel = (model: string, request?: Record<string, unknown>) =>
    normalizeKimiWire(tailed({ ...RECORD, model }, "calls", request), AT)?.calls?.[0]?.model;

  it("books kimi's own model by its bare id: the host names the provider before it", () => {
    expect(bookedModel("kimi-code/k3")).toBe("k3");
    expect(bookedModel("kimi-code/k3.1-pro")).toBe("k3.1-pro");
    // The provider is named once, so it is taken off once.
    expect(bookedModel("kimi-code/kimi-code/k3")).toBe("kimi-code/k3");
  });

  it("books a name of the user's own config under the model the last request went to", () => {
    expect(bookedModel("my-kimi", REQUEST)).toBe("k3-256k");
    expect(bookedModel("my-kimi")).toBe("my-kimi");
  });

  it("books no call without its place or its time", () => {
    const carried = tailed(RECORD, "calls", REQUEST);
    expect(normalizeKimiWire({ ...carried, sourceRef: undefined }, AT)?.calls).toEqual([]);
    expect(normalizeKimiWire({ ...carried, sourceAt: undefined }, AT)?.calls).toEqual([]);
  });

  it("feeds no gauge from an llm.request: its maxTokens was the request's output cap, never the window", () => {
    expect(() => tailed(REQUEST)).toThrow("no declared usage watch");
  });

  it("never carries the prompt out of the wire", () => {
    // `llm.request` holds the whole conversation. Each declaration names a
    // few scalars, so the rest was never copied — the guarantee is
    // structural, not a rule anyone has to remember.
    const call = tailed(RECORD, "calls", REQUEST);
    expect(JSON.stringify(call)).not.toContain("SECRET");
    expect(Object.keys(call.event.context ?? {})).toEqual(["model"]);
  });

  it("books a compaction's cost without reading it as a turn", () => {
    // kimi scopes the compaction request's own spend to the SESSION, and it
    // sits between full_compaction.begin and .complete on the wire. Its cost
    // is real — it is a call like any other. Its input is the context that
    // was just DISCARDED: read as a turn it would put the pre-compaction
    // size on the gauge at the moment the context emptied (measured live:
    // 305k shown against a real 39k).
    const compaction = {
      ...RECORD,
      model: "kimi-code/kimi-for-coding",
      usage: { inputOther: 293_569, output: 2786, inputCacheRead: 11_264, inputCacheCreation: 0 },
      usageScope: "session",
    };
    expect(normalizeKimiWire(tailed(compaction), AT)?.pane).toBeNull();
    expect(normalizeKimiWire(tailed(compaction, "calls"), AT)?.calls?.[0]?.tokens.input).toBe(293_569);
  });

  it("names the session's agents directory as the siblings of its main wire", () => {
    expect(kimiAgentsDirectory("/h/sessions/wd_x/session_1/agents/main/wire.jsonl")).toBe(
      "/h/sessions/wd_x/session_1/agents",
    );
  });

  it("returns null for unrecognizable events", () => {
    expect(normalizeKimiWire({ agent: "kimi" }, AT)).toBeNull();
    expect(
      normalizeKimiWire({ agent: "kimi", event: { type: "turn.prompt" } }, AT),
    ).toBeNull();
  });
});

describe("normalizeKimiUsages", () => {
  /** kimi's own fixture for the full document (kimi-code's managed-usage
   * test): shares, as numbers or numeric strings, each with its reset. */
  const FULL = {
    goods_version: 2,
    usages: {
      limit_5h: { used_ratio: 0.3, reset_time: "2026-09-11T18:00:00Z" },
      limit_7d: { used_ratio: "0.2", reset_time: "2026-09-17T00:00:00Z" },
      limit_month_total: { used_ratio: 0.4, reset_time: "2026-10-01T00:00:00Z" },
      limit_month_code: { used_ratio: 0.25, reset_time: "2026-10-01T00:00:00Z" },
    },
  };
  const windowsOf = (document: unknown) => {
    const account = normalizeKimiUsages(JSON.stringify(document), AT);
    if (account?.kind !== "reported") throw new Error("expected a report");
    return account.windows;
  };

  it("names no meter: each of its limits is the only one of its length, so its order tells it", () => {
    // The host tells a window without a meter by its length, scope and
    // order among its likes; kimi's never have a like, so each keeps the
    // history it always had (a plugin with two limits of one length must
    // name meters).
    const windows = windowsOf(FULL);
    expect(windows.map((window) => window.meter)).toEqual([undefined, undefined, undefined]);
    expect(new Set(windows.map((window) => `${window.windowMinutes}/${window.scope}`)).size).toBe(windows.length);
  });

  it("reports every limit the plan has: 5h, week and the calendar month", () => {
    expect(normalizeKimiUsages(JSON.stringify(FULL), AT)).toEqual({
      kind: "reported",
      reportedAt: AT,
      sourcePaneId: "",
      windows: [
        { usedPct: 30, resetsAt: Date.parse("2026-09-11T18:00:00Z"), windowMinutes: 300 },
        { usedPct: 20, resetsAt: Date.parse("2026-09-17T00:00:00Z"), windowMinutes: 10_080 },
        // The whole month, chat and Code together; Code's share is no
        // window but a part of it, beside the chat's rest.
        {
          usedPct: 40,
          resetsAt: Date.parse("2026-10-01T00:00:00Z"),
          startsAt: Date.parse("2026-09-01T00:00:00Z"),
          windowMinutes: 43_200,
          parts: [
            { name: "kimi", usedPct: 15 },
            { name: "code", usedPct: 25 },
          ],
        },
      ],
    });
  });

  it("reports only the limits the plan has, under the keys the history already uses", () => {
    // A plan with no month: the 5h and the week, unscoped, as before.
    const { limit_5h, limit_7d } = FULL.usages;
    expect(windowsOf({ usages: { limit_5h, limit_7d } })).toEqual([
      { usedPct: 30, resetsAt: Date.parse("2026-09-11T18:00:00Z"), windowMinutes: 300 },
      { usedPct: 20, resetsAt: Date.parse("2026-09-17T00:00:00Z"), windowMinutes: 10_080 },
    ]);
  });

  it("places a month by its own calendar: February is 28 days", () => {
    const [month] = windowsOf({ usages: { limit_month_total: { used_ratio: 0.5, reset_time: "2027-03-01T00:00:00Z" } } });
    expect(month?.startsAt).toBe(Date.parse("2027-02-01T00:00:00Z"));
    expect((month?.resetsAt ?? 0) - (month?.startsAt ?? 0)).toBe(28 * 24 * 3_600_000);
  });

  it("skips an entry without a readable share and keeps the rest; a missing reset is unknown", () => {
    const document = {
      usages: {
        limit_5h: "half",
        limit_7d: { reset_time: "2026-09-17T00:00:00Z" },
        limit_month_total: { used_ratio: 0.4 },
      },
    };
    // Partial: the 5h and the week are named but unreadable, not gone — their
    // last readings stand.
    expect(normalizeKimiUsages(JSON.stringify(document), AT)).toEqual({
      kind: "reported",
      reportedAt: AT,
      sourcePaneId: "",
      partial: true,
      windows: [
        {
          usedPct: 40,
          resetsAt: null,
          windowMinutes: 43_200,
          parts: [
            { name: "kimi", usedPct: 40 },
            { name: "code", usedPct: 0 },
          ],
        },
      ],
    });
    // Every named entry read: a whole claim, so a limit the plan dropped goes.
    expect(normalizeKimiUsages(JSON.stringify({ usages: { limit_month_total: { used_ratio: 0.4 } } }), AT)).not.toHaveProperty("partial");
  });

  it("splits the month as kimi does: Code's share, and the rest of the total", () => {
    const partsOf = (usages: Record<string, unknown>) => windowsOf({ usages }).find((window) => window.windowMinutes === 43_200)?.parts;
    const month = { used_ratio: 0.4, reset_time: "2026-10-01T00:00:00Z" };
    // At kimi's own precision, so that the one rounding a caption does says
    // what kimi-code says (it writes Math.round(ratio * 100)): rounding to
    // hundredths first would turn 15.495 into 15.5 and then 16; the chat's
    // share is the difference to a millionth, which 0.4 − 0.255 rounds down.
    const shown = (total: number, code?: number) =>
      partsOf({ limit_month_total: { used_ratio: total }, ...(code === undefined ? {} : { limit_month_code: { used_ratio: code } }) })?.map(
        (part) => Math.round(part.usedPct),
      );
    expect(shown(0.15495)).toEqual([15, 0]);
    expect(shown(0.4099, 0.25495)).toEqual([15, 25]);
    expect(shown(0.4, 0.255)).toEqual([14, 26]);
    // Code's share unread is none spent.
    expect(partsOf({ limit_month_total: month, limit_month_code: { used_ratio: "lots" } })).toEqual([
      { name: "kimi", usedPct: 40 },
      { name: "code", usedPct: 0 },
    ]);
    // A Code share above the total is a reading, not an error: the rest is none.
    expect(partsOf({ limit_month_total: month, limit_month_code: { used_ratio: 0.5 } })).toEqual([
      { name: "kimi", usedPct: 0 },
      { name: "code", usedPct: 50 },
    ]);
    // Taken apart on the shares as served: a total past its limit less
    // Code's is still all of it, as kimi says.
    expect(partsOf({ limit_month_total: { used_ratio: 1.3 }, limit_month_code: { used_ratio: 0.3 } })).toEqual([
      { name: "kimi", usedPct: 100 },
      { name: "code", usedPct: 30 },
    ]);
    // Code's share is held to 0–1 before it is taken from the total.
    expect(partsOf({ limit_month_total: { used_ratio: 1.5 }, limit_month_code: { used_ratio: 1.2 } })).toEqual([
      { name: "kimi", usedPct: 50 },
      { name: "code", usedPct: 100 },
    ]);
    // Only the month has parts.
    expect(windowsOf(FULL).filter((window) => window.parts !== undefined)).toHaveLength(1);
  });

  it("reports a share in hundredths of a percent, without float residue, within 0–100", () => {
    expect(
      windowsOf({ usages: { limit_5h: { used_ratio: 0.07 }, limit_7d: { used_ratio: 0.004 }, limit_month_total: { used_ratio: 1.3 } } }).map(
        (window) => window.usedPct,
      ),
    ).toEqual([7, 0.4, 100]);
  });

  describe("the booster wallet", () => {
    /** kimi's own fixture (kimi-code's managed-usage test): a CNY booster,
     * capped at ¥200, ¥50 spent this month, ¥100 left of ¥200. */
    const WALLET = {
      balance: { type: "BOOSTER", amount: "20000000000", amountLeft: "10000000000" },
      monthlyChargeLimitEnabled: true,
      monthlyChargeLimit: { currency: "CNY", priceInCents: "20000" },
      monthlyUsed: { currency: "CNY", priceInCents: "5000" },
    };
    const extraOf = (boosterWallet: unknown, usages: unknown = FULL.usages) => {
      const account = normalizeKimiUsages(JSON.stringify({ usages, boosterWallet }), AT);
      return account?.kind === "reported" ? account.extraUsage : account;
    };

    it("is the account's Extra Usage, in major units, beside the windows", () => {
      const account = normalizeKimiUsages(JSON.stringify({ ...FULL, boosterWallet: WALLET }), AT);
      expect(account).toMatchObject({ windows: windowsOf(FULL) });
      expect(account?.kind === "reported" ? account.extraUsage : null).toEqual({
        currency: "CNY",
        usedThisMonth: 50,
        monthlyCap: 200,
        balance: 100,
      });
    });

    it("has no cap unless one is enabled above zero", () => {
      expect(extraOf({ ...WALLET, monthlyChargeLimitEnabled: false })).toMatchObject({ monthlyCap: null });
      expect(extraOf({ ...WALLET, monthlyChargeLimit: { currency: "CNY", priceInCents: "0" } })).toMatchObject({ monthlyCap: null });
      expect(extraOf({ ...WALLET, monthlyChargeLimit: undefined })).toMatchObject({ monthlyCap: null });
    });

    it("takes the cap's currency, else the spend's, else USD", () => {
      expect(extraOf({ ...WALLET, monthlyChargeLimit: { priceInCents: 100 } })).toMatchObject({ currency: "CNY" });
      expect(extraOf({ ...WALLET, monthlyChargeLimit: undefined, monthlyUsed: { priceInCents: 100, currency: "" } })).toMatchObject({
        currency: "USD",
        usedThisMonth: 1,
      });
    });

    it("counts a sliver of a cent left as a cent, and nothing left as nothing", () => {
      const balance = (amountLeft: unknown) => extraOf({ ...WALLET, balance: { ...WALLET.balance, amountLeft } });
      expect(balance(1)).toMatchObject({ balance: 0.01 });
      expect(balance(2_500_000)).toMatchObject({ balance: 0.03 });
      expect(balance(undefined)).toMatchObject({ balance: 0 });
    });

    it("is none without a booster balance above zero", () => {
      expect(extraOf({})).toBeUndefined();
      expect(extraOf({ ...WALLET, balance: { type: "PLAN", amount: "20000000000" } })).toBeUndefined();
      expect(extraOf({ ...WALLET, balance: { type: "BOOSTER", amount: "0" } })).toBeUndefined();
      expect(extraOf({ ...WALLET, balance: { type: "BOOSTER" } })).toBeUndefined();
    });

    it("is a claim on its own when the document names no limit", () => {
      expect(extraOf(WALLET, {})).toMatchObject({ currency: "CNY" });
      expect(normalizeKimiUsages(JSON.stringify({ boosterWallet: WALLET }), AT)).toMatchObject({ windows: [] });
    });
  });

  it("reads nothing from the legacy document, garbage or an empty one", () => {
    // The keys kimi no longer reads: a usage row, limit rows and a quota.
    const legacy = {
      usage: { limit: "50", used: "12", resetTime: "2026-07-21T00:00:00Z" },
      limits: [{ window: { duration: 300, timeUnit: "TIME_UNIT_MINUTE" }, detail: { limit: "30", used: "3" } }],
      totalQuota: { limit: "100", remaining: "80" },
    };
    expect(normalizeKimiUsages(JSON.stringify(legacy), AT)).toBeNull();
    expect(normalizeKimiUsages("not json", AT)).toBeNull();
    expect(normalizeKimiUsages("{}", AT)).toBeNull();
    expect(normalizeKimiUsages(JSON.stringify({ usages: {} }), AT)).toBeNull();
  });
});
