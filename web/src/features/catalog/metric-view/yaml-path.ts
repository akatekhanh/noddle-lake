// Finds the line of a validation problem's YAML path (MetricViewProblem.path,
// e.g. "measures[1].expr" or "joins[0].joins[1].on") in the text the user is
// editing, so the editor can mark it. Block-style YAML only (what the editor
// and the draft write); a flow collection or anything unexpected stops at
// the deepest part found. Pure, for tests.

type Segment = { key: string } | { index: number };

function segments(path: string): Segment[] {
  const out: Segment[] = [];
  for (const part of path.split(".")) {
    const match = /^([^[\]]*)((?:\[\d+\])*)$/.exec(part);
    if (!match) return out;
    if (match[1]) out.push({ key: match[1] });
    for (const index of match[2]!.matchAll(/\[(\d+)\]/g)) out.push({ index: Number(index[1]) });
  }
  return out;
}

const blank = (line: string) => line.trim() === "" || line.trim().startsWith("#");
const indentOf = (line: string) => line.length - line.trimStart().length;
const KEY = /^(\s*)((?:-\s+)*)([A-Za-z_][\w-]*|"[^"]*"|'[^']*')\s*:(?:\s|$)/;

/** Column a line's key starts at (after list dashes), and the key. */
function keyAt(line: string): { col: number; key: string } | null {
  const match = KEY.exec(line);
  if (!match) return null;
  return { col: match[1]!.length + match[2]!.length, key: match[3]!.replace(/^["']|["']$/g, "") };
}

/** End (exclusive) of the value block of a key or item starting at `at` whose content sits right of `col`. */
function blockEnd(lines: string[], at: number, col: number, end: number, dashOk: boolean): number {
  for (let i = at + 1; i < end; i += 1) {
    const line = lines[i]!;
    if (blank(line)) continue;
    const indent = indentOf(line);
    if (indent < col) return i;
    if (indent === col && !(dashOk && line.trimStart().startsWith("-"))) return i;
  }
  return end;
}

/** 0-based line of `path` in `text`, or null for the document itself (empty path) or no match at all. */
export function lineOfPath(text: string, path: string): number | null {
  const parts = segments(path);
  if (parts.length === 0) return null;
  const lines = text.split("\n");
  let from = 0;
  let to = lines.length;
  let found: number | null = null;
  for (const part of parts) {
    if ("key" in part) {
      // Keys of this mapping sit at the smallest key column of the range.
      const keys = lines.slice(from, to).map((line, offset) => ({ at: from + offset, info: blank(line) ? null : keyAt(line) }));
      const cols = keys.flatMap((k) => (k.info ? [k.info.col] : []));
      if (cols.length === 0) return found;
      const col = Math.min(...cols);
      const hit = keys.find((k) => k.info && k.info.col === col && k.info.key === part.key);
      if (!hit) return found;
      found = hit.at;
      // A plain key may hold a list at its own column; a key on a "- " line may not.
      to = blockEnd(lines, hit.at, col, to, indentOf(lines[hit.at]!) === col);
      from = hit.at + 1;
    } else {
      const items: number[] = [];
      let dashCol = -1;
      for (let i = from; i < to; i += 1) {
        const line = lines[i]!;
        if (blank(line) || !line.trimStart().startsWith("-")) continue;
        const indent = indentOf(line);
        if (dashCol === -1) dashCol = indent;
        if (indent === dashCol) items.push(i);
      }
      const start = items[part.index];
      if (start === undefined) return found;
      found = start;
      to = items[part.index + 1] ?? to;
      from = start;
    }
  }
  return found;
}
