// @vitest-environment happy-dom
import { appendFileSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it, vi } from "vitest";
import type { PluginRpc } from "@keepdeck/plugin-api";
import { present } from "@keepdeck/plugin-api/testing";
import { activateCodex } from "../plugins/codex/src/index.testSupport";
import { createDeckActions } from "../src/app/deckActions";
import { createDeckStore } from "../src/app/deckStore";
import { createPaneAttribution } from "../src/app/paneAttribution";
import { createLimitsFeed } from "../src/app/limitsFeed";
import { createLimitsIntake } from "../src/app/limitsIntake";
import { createPaneModels } from "../src/app/paneModels";
import { createPaneUsage } from "../src/app/paneUsage";
import { createUsageChannel } from "../src/app/usageChannel";
import { seatOnRoot } from "../src/domain/deck/teams/testSupport";
import { createWorkspaceInstance } from "../src/domain/workspaceInstance";
import { limitsClaim, limitsPaneAnew, limitsSubscribe } from "../src/ipc/limits";
import { unwatchSessionFile, watchSessionFile } from "../src/ipc/usage";
import { useHost } from "../src/testing/host/host";

describe("Codex account limits across a plan change", () => {
  const host = useHost();

  it("keeps the last account through a failed read, then accepts only the new account snapshot across live tails", async () => {
    const { home, work, until } = host();
    const lastAccounts = join(home, "usage-cache.json");
    const sentAt = Date.now() - 10_000;
    const week = { windowMinutes: 10_080, resetsAt: null };
    const seeded = JSON.stringify({
      version: 1,
      accounts: {
        codex: {
          kind: "reported", reportedAt: sentAt - 100, statedAt: sentAt - 300,
          windows: [
            { ...week, meter: "codex/primary", usedPct: 2 },
            { ...week, meter: "codex/secondary", usedPct: 1, readAt: sentAt - 200 },
          ],
        },
      },
    });
    await host().relaunch("quit", () => writeFileSync(lastAccounts, seeded));
    const request = vi.fn<PluginRpc["request"]>()
      .mockRejectedValueOnce(new Error("401 token_expired"))
      .mockResolvedValue({
        sentAt,
        result: JSON.stringify({ rateLimits: {
          limitId: "codex", primary: { windowDurationMins: 10_080, usedPercent: 3 },
          secondary: null, individualLimit: null,
        } }),
      });
    const entry = activateCodex(null, { request });
    const watches = present(entry.usage?.tail?.watches, "Codex watches");
    const deck = createDeckStore();
    const limits = createLimitsFeed(limitsSubscribe);
    const intake = createLimitsIntake({ claim: limitsClaim, anew: limitsPaneAnew });
    const usage = createPaneUsage(intake.anew);
    const attribution = createPaneAttribution({
      workspaces: () => deck.getSnapshot().workspaces,
      reports: () => true,
      swapSources: () => [],
    });
    const channel = createUsageChannel(deck, { list: () => [{ entry }], subscribe: () => () => {} }, usage,
      createPaneModels(() => {}), attribution, { subscribe: () => () => {}, dispose() {} }, { feed: limits, intake });
    const codex = () => limits.getSnapshot()?.agents.find((known) => known.agent === "codex");
    const windows = () => {
      const account = codex()?.account;
      return account?.kind === "reported" ? account.windows.map(({ meter, usedPct, readAt }) => ({ meter, usedPct, readAt })) : null;
    };
    const ids = ["old", "new"];
    try {
      await until("boot read failed and the last account is shown", () => request.mock.calls.length > 0 && windows() !== null);
      expect(codex()?.reportedAt).toBe(sentAt - 100);
      expect(windows()).toEqual([
        { meter: "codex/primary", usedPct: 2, readAt: sentAt - 100 },
        { meter: "codex/secondary", usedPct: 1, readAt: sentAt - 200 },
      ]);

      createDeckActions(deck).createWorkspace(seatOnRoot({
        id: "ws", instance: createWorkspaceInstance(), name: "ws", folders: [{ id: "root", path: work }], worktreeBaseDir: null,
        panes: ids.map((id) => ({ id, agentType: "codex" })),
      }));
      await until("the live poll replaced both weeks", () => codex()?.reportedAt === sentAt);
      const confirmed = [{ meter: "codex/primary", usedPct: 3, readAt: sentAt }];
      expect(windows()).toEqual(confirmed);

      // Two real native tails. The older session reports the former pair
      // AFTER the poll, and the newer one still carries a different percent.
      for (const id of ids) {
        const path = join(work, id + ".jsonl");
        writeFileSync(path, "");
        await watchSessionFile(id, { path, agent: "codex", session: id, watches, siblings: null, since: null }, null);
        const weekly = { window_minutes: 10_080, used_percent: 1 };
        const pair = { primary: { window_minutes: 300, used_percent: 85 }, secondary: weekly };
        const single = { primary: { ...weekly, used_percent: 4 }, secondary: null };
        appendFileSync(path, JSON.stringify({
          timestamp: new Date().toISOString(), type: "event_msg",
          payload: {
            type: "token_count", rate_limits: { limit_id: "codex", ...(id === "old" ? pair : single) },
            info: { model_context_window: 258_400, last_token_usage: { total_tokens: 171_847 } },
          },
        }) + "\n");
        await until(id + " pane received its context", () => usage.getSnapshot().panes.get(id)?.context?.usedPct === 65);
        expect(windows()).toEqual(confirmed);
      }
      await until("the confirmed reading reached disk", () => readFileSync(lastAccounts, "utf8").includes(`"statedAt":${sentAt}`));
      const saved: unknown = JSON.parse(readFileSync(lastAccounts, "utf8"));
      expect(saved).toMatchObject({
        accounts: { codex: { reportedAt: sentAt, statedAt: sentAt, windows: [{ meter: "codex/primary", usedPct: 3 }] } },
      });
    } finally {
      channel.dispose();
      for (const id of ids) await unwatchSessionFile(id);
    }
  });
});
