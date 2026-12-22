/** A tip of several lines (`Tooltip`), each wrapping rather than cut. */
export function TipLines({ lines }: { lines: readonly string[] }) {
  return (
    <>
      {lines.map((line, at) => (
        <span key={at} className="kd-tip__line">
          {line}
        </span>
      ))}
    </>
  );
}
