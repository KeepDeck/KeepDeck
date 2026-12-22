import { invoke } from "@tauri-apps/api/core";

/** The page can show notices now, or by other settings than before: what was
 * not shown until now is asked for again. */
export async function usagePageListens(): Promise<void> {
  await invoke("usage_page_listens");
}

/** Which of the awards that `attempt` asked for were shown. */
export async function usageAwardsShown(attempt: number, ids: readonly string[]): Promise<void> {
  await invoke("usage_awards_shown", { attempt, ids });
}

/** Whether the digest that `attempt` asked for was shown. */
export async function usageDigestShown(attempt: number, shown: boolean): Promise<void> {
  await invoke("usage_digest_shown", { attempt, shown });
}
