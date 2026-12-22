/** A tip of several lines (`Tooltip`), each wrapping rather than cut. */
export function TipLines({ lines }: { lines: readonly string[] }) {
  return (
    <>
      {lines.map((line) => (
        <span key={line} className="kd-tip__line">
          {line}
        </span>
      ))}
    </>
  );
}
