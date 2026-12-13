// @vitest-environment happy-dom
import { appendFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it, vi } from "vitest";
import type { PluginRpc } from "@keepdeck/plugin-api";
import { present } from "@keepdeck/plugin-api/testing";
import { activateCodex } from "../plugins/codex/src/index.testSupport";
import { createDeckActions } from "../src/app/deckActions";
import { createDeckStore } from "../src/app/deckStore";
import { createPaneAttribution } from "../src/app/paneAttribution";
import { createUsageChannel } from "../src/app/usageChannel";
import { createUsageManager } from "../src/app/usageManager";
import { initUsagePersistence } from "../src/app/usagePersistence";
import { seatOnRoot } from "../src/domain/deck/teams/testSupport";
import { hydrateUsageCache } from "../src/domain/usage";
import { panelWindows } from "../src/domain/usage/format";
import { providerWindowGroups } from "../src/domain/usage/providerWindows";
import { createWorkspaceInstance } from "../src/domain/workspaceInstance";
import { loadUsageCache, saveUsageCache, unwatchSessionFile, watchSessionFile } from "../src/ipc/usage";
import { answersTo, useHost } from "../src/testing/host/host";

describe("Codex account limits across a plan change", () => {
  const host = useHost();

  it("keeps the cache through a failed read, then accepts only the new account snapshot across live tails", async () => {
    const { work, until } = host();
    const sentAt = Date.now() - 10_000;
    const week = { windowMinutes: 10_080, resetsAt: null };
    await saveUsageCache(JSON.stringify({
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
    }));
    const afterSeed = host().tape.length;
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
    const usage = createUsageManager();
    const stopPersistence = initUsagePersistence(usage);
    const attribution = createPaneAttribution({
      workspaces: () => deck.getSnapshot().workspaces,
      reports: () => true,
      swapSources: () => [],
    });
    const channel = createUsageChannel(deck, { list: () => [{ entry }], subscribe: () => () => {} }, usage,
      attribution, { subscribe: () => () => {}, dispose() {} });
    const account = () => usage.getSnapshot().accounts.get("codex");
    const ids = ["old", "new"];
    try {
      await until("boot read failed and the old cache loaded", () => request.mock.calls.length > 0 && !!account());
      expect(account()).toMatchObject({ reportedAt: sentAt - 100, windows: [{ usedPct: 2 }, { usedPct: 1 }] });

      createDeckActions(deck).createWorkspace(seatOnRoot({
        id: "ws", instance: createWorkspaceInstance(), name: "ws", cwd: work, worktreeBaseDir: null,
        panes: ids.map((id) => ({ id, agentType: "codex" })),
      }));
      await until("the live poll replaced both cached weeks", () => account()?.reportedAt === sentAt);
      const confirmed = present(account(), "confirmed account");
      expect(panelWindows(confirmed)).toMatchObject([{ meter: "codex/primary", usedPct: 3 }]);

      // Two real native tails. The older session reports the former pair
      // AFTER the poll, and the newer one still carries a different percent.
      for (const id of ids) {
        const path = join(work, id + ".jsonl");
        writeFileSync(path, "");
        await watchSessionFile(id, { path, agent: "codex", session: id, watches, siblings: null, since: null });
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
        expect(account()).toBe(confirmed);
      }
      const groups = providerWindowGroups(usage.getSnapshot().accounts, [], new Map(), Date.now());
      expect(groups).toMatchObject([{ agent: "codex", rows: [{ reportedAt: sentAt, window: { usedPct: 3 } }] }]);

      await until("the confirmed reading reached disk", () => answersTo(host(), "usage_cache_save", afterSeed).length > 0);
      const restored = hydrateUsageCache(present(await loadUsageCache(), "saved cache")).get("codex");
      expect(restored).toMatchObject({
        statedAt: sentAt,
        account: { reportedAt: sentAt, windows: [{ meter: "codex/primary", usedPct: 3 }] },
      });
    } finally {
      channel.dispose();
      stopPersistence();
      for (const id of ids) await unwatchSessionFile(id);
    }
  });
});
