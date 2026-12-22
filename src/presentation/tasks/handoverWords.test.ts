import { describe, expect, it } from "vitest";
import type { Handover } from "../../ipc/generated/tasks/Handover";
import type { LogAuthor } from "../../ipc/generated/tasks/LogAuthor";
import type { MoveKind } from "../../ipc/generated/tasks/MoveKind";
import { handoverWords } from "./handoverWords";
import { momentOf } from "./moment";

const NOW = 100_000_000;
const AT = NOW - 7_200_000;
const by = (address: string): LogAuthor => ({ kind: "role", address });
const handedIn = (fields: Partial<Handover> = {}): Handover => ({ by: by("impl-1"), at: AT, round: 1, comment: null, then: null, ...fields });
/** What came of it: `kind` by `who`, `after` ms later. */
const came = (kind: MoveKind, who: LogAuthor = by("lead"), after = 40_000, closedAt: number | null = null) =>
  handoverWords(handedIn({ then: { by: who, at: AT + after, kind } }), closedAt, NOW).then;

describe("the words of a hand-in", () => {
  it("say who, which time from the second on, and the comment by its number", () => {
    expect(handoverWords(handedIn(), null, NOW)).toEqual({ label: "Handed in", by: "by impl-1", comment: null, at: momentOf(AT, NOW), then: null });
    expect(handoverWords(handedIn({ round: 2, comment: 6 }), null, NOW)).toMatchObject({ by: "by impl-1, 2nd time", comment: { words: "comment 6", n: 6 } });
    const times = [3, 4, 11, 21].map((round) => handoverWords(handedIn({ by: { kind: "person" }, round }), null, NOW).by);
    expect(times).toEqual(["by you, 3rd time", "by you, 4th time", "by you, 11th time", "by you, 21st time"]);
  });

  it("say what came of it, by whom and how much later, for every move there is", () => {
    const kinds: MoveKind[] = ["accept", "sendBack", "takeBack", "cancel", "block", "park", "queue", "start", "unblock", "handIn", "reopen", "transfer"];
    expect(kinds.map((kind) => came(kind))).toEqual([
      "accepted by lead 40s later",
      "sent back by lead 40s later",
      "taken back by lead 40s later",
      "cancelled by lead 40s later",
      "moved to Blocked by lead 40s later",
      "moved to Backlog by lead 40s later",
      "moved to To do by lead 40s later",
      "started by lead 40s later",
      "unblocked by lead 40s later",
      "handed in again by lead 40s later",
      "reopened by lead 40s later",
      "transferred by lead 40s later",
    ]);
    expect([came("accept", by("lead"), 20 * 60_000), came("accept", { kind: "person" }, 2 * 3_600_000)]).toEqual(["accepted by lead 20m later", "accepted by you 2h later"]);
  });

  it("name no one twice: who took back their own, and who closed it, said under the heading", () => {
    expect(came("takeBack", by("impl-1"))).toBe("taken back 40s later");
    expect(came("accept", by("impl-1"))).toBe("accepted by impl-1 40s later");
    expect(came("accept", by("lead"), 40_000, AT + 40_000)).toBe("accepted 40s later");
    // Closed by a later move: the heading names another.
    expect(came("accept", by("lead"), 40_000, AT + 90_000)).toBe("accepted by lead 40s later");
  });
});
