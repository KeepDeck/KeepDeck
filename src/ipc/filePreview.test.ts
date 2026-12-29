import { expect, it, vi } from "vitest";
import { projectPreviewOpen } from "./filePreview";

const invoke = vi.hoisted(() => vi.fn<(name: string, args: Record<string, string>) => Promise<unknown>>());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

it("cancels the original request when the same path reopens and drops its late success", async () => {
  const first = new AbortController();
  let resolve!: (value: unknown) => void;
  const late = new Promise<unknown>(done => { resolve = done; });
  invoke.mockReturnValueOnce(late).mockResolvedValueOnce({ version: "second" }).mockResolvedValueOnce(null);
  const old = projectPreviewOpen("/work/file", first.signal);
  const fresh = projectPreviewOpen("/work/file");
  first.abort();
  const [a, b, cancel] = invoke.mock.calls;
  expect(a[1].requestId).not.toBe(b[1].requestId);
  expect(cancel).toEqual(["project_preview_cancel", { requestId: a[1].requestId }]);
  resolve({ version: "first" });
  await expect(old).rejects.toBe("cancelled");
  await expect(fresh).resolves.toEqual({ version: "second" });
});
