import { expect, it, vi } from "vitest";
import { DEFAULT_SETTINGS } from "../domain/settings";
import { createWorkspaceInstance } from "../domain/workspaceInstance";
import { createNotificationCenter } from "./notificationCenter";
import { createReviewNotices, type ReviewDestination } from "./reviewNotices";

const settings = vi.hoisted(() => ({ enabled: true }));
vi.mock("./settingsManager", () => ({
  getSettings: () => ({ notifications: { ...DEFAULT_SETTINGS.notifications, enabled: settings.enabled } }),
  subscribeSettings: () => () => {},
}));
const banner = vi.hoisted(() => vi.fn());
vi.mock("../ipc/notify", () => ({ sendSystemNotification: banner }));
vi.mock("./windowFocus", () => ({ isWindowFocused: () => false }));

const notice = { id: "unique", review: "r", publication: "p", number: 7 };

function setup() {
  let active = true;
  let wake = () => {};
  const scope = {
    owner: "owner", key: "key", current: () => active,
    target: { workspace: "ws-1", instance: createWorkspaceInstance(), team: null, assignedAt: 1 },
  };
  const center = createNotificationCenter();
  const port = {
    pending: vi.fn(async () => [notice]),
    received: vi.fn(async () => {}),
    open: vi.fn(async () => [{ thread: "thread", location: null }]),
    link: vi.fn(async () => {}),
    thread: vi.fn(async () => ({ tasks: [], root: { id: "m", round: 1, body: "comment" }, quote: "original", replies: [], next: null })),
    changed: async (cb: () => void) => {
      wake = cb;
      return () => {};
    },
  };
  const carrier = createReviewNotices(center.notify, port);
  carrier.select(scope);
  carrier.start();
  return { carrier, scope, center, port, refresh: () => wake(), revoke: () => { active = false; } };
}

it("reports refusal and retries a lost receipt without bringing a dismissed review back", async () => {
  settings.enabled = false;
  const { carrier, scope, center, port, refresh } = setup();
  await vi.waitFor(() => expect(port.received).toHaveBeenCalledWith(scope, notice, false));
  expect(center.getNotifications()).toHaveLength(0);
  settings.enabled = true;
  port.received.mockRejectedValueOnce(new Error());
  refresh();
  await vi.waitFor(() => expect(port.received).toHaveBeenCalledWith(scope, notice, true));
  expect(center.getNotifications()).toMatchObject([{ tag: "review:unique", source: { publication: "p" } }]);
  center.clearAllNotifications();
  refresh();
  await vi.waitFor(() => expect(port.received).toHaveBeenCalledTimes(3));
  expect(center.getNotifications()).toHaveLength(0);
  expect(banner).not.toHaveBeenCalled();
  carrier.dispose();
});

it.each([false, true])("retries the same publication in a fresh bell after losing the page before its receipt (cleared %s)", async cleared => {
  const { carrier, scope, center, port } = setup();
  let interrupt!: () => void;
  port.received.mockImplementationOnce(() => new Promise<void>((_, reject) => {
    interrupt = () => reject(new Error("page closed before commit"));
  }));
  await vi.waitFor(() => expect(port.received).toHaveBeenCalledWith(scope, notice, true));
  const entry = { tag: "review:unique", source: { type: "review", review: "r", publication: "p", number: 7 } };
  expect(center.getNotifications()).toMatchObject([entry]);
  if (cleared) center.clearAllNotifications();
  carrier.dispose();
  interrupt();

  // The replacement page starts with no in-memory history. The store
  // still offers the original delivery until its receipt commits.
  const next = createNotificationCenter();
  const resumed = createReviewNotices(next.notify, port);
  const reopened = { ...scope, owner: "replacement" };
  resumed.select(reopened);
  resumed.start();
  try {
    await vi.waitFor(() => expect(port.received).toHaveBeenCalledWith(reopened, notice, true));
    expect(next.getNotifications()).toMatchObject([entry]);
    expect(center.getNotifications()).toHaveLength(cleared ? 0 : 1);
    expect(port.received).toHaveBeenCalledTimes(2);
    expect(banner).not.toHaveBeenCalled();
  } finally { resumed.dispose(); }
});

it("continues the batch while a receipt repeatedly fails and retries only on wake", async () => {
  const { carrier, scope, center, port, refresh } = setup();
  const next = { ...notice, id: "next", publication: "next-publication", number: 8 };
  port.pending.mockResolvedValueOnce([notice, next]);
  port.received.mockRejectedValueOnce(new Error()).mockResolvedValueOnce(undefined).mockRejectedValueOnce(new Error());
  await vi.waitFor(() => expect(port.received).toHaveBeenCalledWith(scope, next, true));
  expect(center.getNotifications()).toHaveLength(2);
  center.clearAllNotifications();
  refresh();
  await vi.waitFor(() => expect(port.received).toHaveBeenCalledTimes(3));
  expect(port.pending).toHaveBeenCalledTimes(2);
  expect(center.getNotifications()).toEqual([]);
  refresh();
  await vi.waitFor(() => expect(port.received).toHaveBeenCalledTimes(4));
  expect(center.getNotifications()).toEqual([]);
  carrier.dispose();
});

it("resolves the stored link on click and discards late content on revocation", async () => {
  const { carrier, center, revoke } = setup();
  await vi.waitFor(() => expect(center.getNotifications()).toHaveLength(1));
  const { source } = center.getNotifications()[0];
  if (source.type !== "review") throw new Error();
  const show = vi.fn<(review: ReviewDestination | null) => void>();
  await carrier.open(source, show);
  const review = show.mock.calls[0][0];
  if (!review) throw new Error();
  expect(await review.thread("thread", 0)).toMatchObject({ quote: "original", root: { body: "comment" } });
  const reply = review.thread("thread", 0);
  const late = carrier.open(source, show);
  revoke();
  expect(await reply).toBeNull();
  await late;
  expect(show).toHaveBeenCalledTimes(1);
  carrier.dispose();
});
