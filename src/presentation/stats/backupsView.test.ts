import { describe, expect, it } from "vitest";
import { backupsView } from "./backupsView";
import { statusOf } from "./ledgerStatus.testSupport";

const WRONG = statusOf({ trouble: { code: "refused" } });

describe("the backups of the usage history", () => {
  it("are not shown while there are none", () => {
    expect(backupsView([], WRONG)).toBeNull();
  });

  it("are shown only while something is wrong with it", () => {
    const backups = [{ name: "a.bak", bytes: 1, at: 0, kind: null, command: [] }];
    expect([null, statusOf({}), statusOf({ loading: true })].map((status) => backupsView(backups, status))).toEqual([null, null, null]);
    expect(backupsView(backups, WRONG)?.rows).toHaveLength(1);
  });

  it("each come with their date, their size and the command, ready to paste", () => {
    const command = ["/usr/bin/env", "KEEPDECK_HOME=/Users/a b/keepdeck", "/Applications/KeepDeck.app/keepdeck", "--restore-usage", "usage.sqlite.v4.bak"];
    const view = backupsView([{ name: "usage.sqlite.v4.bak", bytes: 152_340_000, at: new Date(2026, 10, 8, 14, 5).getTime(), kind: "beforeUpdate", command }], WRONG);
    expect(view?.title).toBe("Backups of your usage history (1)");
    expect(view?.rows).toEqual([
      {
        name: "usage.sqlite.v4.bak",
        kind: "before an update",
        from: "Nov 8, 2026, 14:05",
        size: "152.3 MB",
        command: "/usr/bin/env 'KEEPDECK_HOME=/Users/a b/keepdeck' /Applications/KeepDeck.app/keepdeck --restore-usage usage.sqlite.v4.bak",
      },
    ]);
  });

  it("name one a restore replaced or a repair began from, and guess at none KeepDeck did not make", () => {
    const backup = { name: "a.bak", bytes: 1, at: 0, command: [] };
    const view = backupsView([
      { ...backup, kind: "replacedByRestore" },
      { ...backup, kind: "beforeRepair" },
      { ...backup, kind: null },
    ], WRONG);
    expect(view?.rows.map((row) => row.kind)).toEqual(["replaced by a restore", "before a repair", null]);
  });
});
