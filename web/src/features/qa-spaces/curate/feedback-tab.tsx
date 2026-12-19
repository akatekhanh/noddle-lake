"use client";

import { ThumbsDown, ThumbsUp } from "lucide-react";
import { Card, Chip, DataTable, EmptyState, type Column } from "@/components/kit";
import { PrincipalChip, RelativeTime } from "@/components/patterns";
import type { QaFeedbackItem } from "../api";
import { useQaFeedback } from "../queries";

// Feedback review (listQaFeedback, CAN_EDIT): every rated answer of the
// space, newest first - question, SQL, rating, comment, asker and time.
// Never rows: results are not stored anywhere.

const columns: Column<QaFeedbackItem>[] = [
  {
    id: "question",
    header: "Question",
    flex: true,
    cell: (f) => (
      <div className="flex min-w-0 flex-col gap-1">
        <span className="break-words text-ink">{f.question}</span>
        {f.trusted ? (
          <span>
            <Chip size="sm" tone="soft">
              Trusted
            </Chip>
          </span>
        ) : null}
        {f.sql ? (
          <details>
            <summary className="cursor-pointer text-2xs text-muted">SQL</summary>
            <pre className="mt-1 font-mono text-2xs whitespace-pre-wrap text-foreground">{f.sql}</pre>
          </details>
        ) : null}
        {f.comment ? <span className="text-xs text-foreground italic">{f.comment}</span> : null}
      </div>
    ),
  },
  {
    id: "rating",
    header: "Rating",
    sortValue: (f) => f.rating,
    cell: (f) =>
      f.rating === "up" ? (
        <span className="inline-flex items-center gap-1 text-xs text-foreground">
          <ThumbsUp aria-hidden className="size-3.5" /> Good
        </span>
      ) : (
        <span className="inline-flex items-center gap-1 text-xs text-destructive">
          <ThumbsDown aria-hidden className="size-3.5" /> Bad
        </span>
      ),
  },
  { id: "asker", header: "Asker", hideBelow: "md", sortValue: (f) => f.asker, cell: (f) => <PrincipalChip name={f.asker} /> },
  { id: "at", header: "Rated", sortValue: (f) => f.at, cell: (f) => <RelativeTime ms={f.at} className="text-xs tabular-nums" /> },
];

export function FeedbackTab({ spaceId }: { spaceId: string }) {
  const q = useQaFeedback(spaceId, true);
  return (
    <Card flush>
      <DataTable
        aria-label="Feedback"
        columns={columns}
        rows={q.data}
        rowKey={(f) => `${f.conversation_id}-${f.message_id}`}
        error={q.error}
        onRetry={() => void q.refetch()}
        defaultSort={{ id: "at", desc: true }}
        empty={<EmptyState kind="no-data" compact description="No rated answers yet. Askers rate answers with thumbs up or down." />}
      />
    </Card>
  );
}
