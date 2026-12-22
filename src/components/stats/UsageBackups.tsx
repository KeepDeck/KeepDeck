import { useRuntimePart } from "../../app/runtimeContext";
import type { BackupsView } from "../../presentation/stats/backupsView";

/** The copies the usage history can go back to, folded away: they are looked
 * for when something went wrong, and not read every day. */
export function UsageBackups({ view }: { view: BackupsView }) {
  const { writeText } = useRuntimePart("clipboard");
  return (
    <details className="stats__backups">
      <summary>{view.title}</summary>
      <p>{view.hint}</p>
      <ul>
        {view.rows.map((row) => (
          <li key={row.name}>
            <span className="kd-selectable">{row.name}</span>
            {row.kind && <span>{row.kind}</span>}
            <span>{row.from}</span>
            <span>{row.size}</span>
            <button type="button" className="form__cancel" title={row.command} onClick={() => void writeText(row.command)}>
              {view.copy}
            </button>
          </li>
        ))}
      </ul>
    </details>
  );
}
