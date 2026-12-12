// Server-sent events of an OpenAI-compatible chat stream: `data: {json}`
// lines, events separated by a blank line, `data: [DONE]` at the end.
// Comments (`: ...`) and other fields are ignored.

export type ChatChunk = {
  choices?: { delta?: { content?: string | null; role?: string } }[];
  usage?: { prompt_tokens?: number; completion_tokens?: number; total_tokens?: number } | null;
};

export type SseParse = { events: ChatChunk[]; rest: string; finished: boolean };

/** Parses every complete event in `buffer`; the incomplete tail comes back as `rest`. */
export function parseSseChunk(buffer: string): SseParse {
  const normalized = buffer.replace(/\r\n/g, "\n");
  const blocks = normalized.split("\n\n");
  const rest = blocks.pop() ?? "";
  const events: ChatChunk[] = [];
  let finished = false;
  for (const block of blocks) {
    const data = block
      .split("\n")
      .filter((line) => line.startsWith("data:"))
      .map((line) => line.slice(5).replace(/^ /, ""))
      .join("\n");
    if (data === "") continue;
    if (data.trim() === "[DONE]") {
      finished = true;
      break;
    }
    try {
      events.push(JSON.parse(data) as ChatChunk);
    } catch {
      // A malformed event is skipped; the stream goes on.
    }
  }
  return { events, rest: finished ? "" : rest, finished };
}
