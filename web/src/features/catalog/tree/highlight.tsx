/** Marks the filter match inside a name. */
export function Highlight({ text, match }: { text: string; match: string }) {
  const at = match ? text.toLowerCase().indexOf(match) : -1;
  if (at < 0) return <>{text}</>;
  return (
    <>
      {text.slice(0, at)}
      <mark className="rounded-sm bg-ochre/30 text-ink">{text.slice(at, at + match.length)}</mark>
      {text.slice(at + match.length)}
    </>
  );
}
