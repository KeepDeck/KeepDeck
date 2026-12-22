import { Markdown } from "@keepdeck/ui-kit/Markdown";
import type { ChangelogEntry } from "../../domain/changelog";
import { useRuntimePart } from "../../app/runtimeContext";

/**
 * The accumulated release notes a user will move to by accepting this update —
 * every published release between the installed version and the target. The
 * updater fetches these from the channel's `changelog.json` over TLS; this
 * component only renders them. Entries arrive already sliced and newest-first
 * (see `sliceChangelog`) — the version being offered heads the list, hence the
 * `reversed` list (markers are hidden, but the descending order is real).
 *
 * The notes are NOT trusted: the changelog is fetched unsigned (only the
 * update BUNDLE is minisign-verified, on install). `Markdown` draws them
 * inert: raw HTML as text, and only an http(s) link opens — in the user's
 * browser.
 */
export function UpdateChangelog({
  entries,
}: {
  entries: readonly ChangelogEntry[];
}) {
  const { openUrl } = useRuntimePart("shell");
  if (entries.length === 0) return null;
  return (
    <div className="settings__changelog">
      <span className="form__label">What's new</span>
      <ol reversed className="settings__changelog-list">
        {entries.map((entry) => (
          <li key={entry.version} className="settings__changelog-entry">
            <header className="settings__changelog-version">
              <span>{entry.version}</span>
              {entry.date ? (
                <time className="settings__changelog-date">{entry.date}</time>
              ) : null}
            </header>
            <Markdown text={entry.notes} onOpenUrl={openUrl} />
          </li>
        ))}
      </ol>
    </div>
  );
}
