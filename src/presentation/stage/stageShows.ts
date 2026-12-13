/**
 * Whether the stage shows, given whether it `shown` already, whether the
 * deck is `ready` — loaded — and whether the frame of every workspace on it
 * is `filled` in.
 *
 * It shows once the deck is ready and its frames are in: there is no stage
 * before, as there is none before the deck is ready — the deck before it is
 * loaded, with no workspace on it, has every frame it needs and says nothing
 * of the deck to come. From then on it stays for the page's life: taking it
 * down would tear down every terminal on it, so a workspace whose frame is
 * not in after that draws its tiles hidden.
 */
export function stageShows(shown: boolean, ready: boolean, filled: boolean): boolean {
  return shown || (ready && filled);
}
