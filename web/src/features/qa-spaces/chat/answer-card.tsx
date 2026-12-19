"use client";

import { BadgeCheck, ChevronRight } from "lucide-react";
import { Chip, EmptyState } from "@/components/kit";
import { CopyButton } from "@/components/patterns";
import type { QaFeedback } from "../api";
import type { Answer, QaStatusState } from "../events";
import { AnswerResult } from "./answer-result";
import { FeedbackButtons } from "./feedback-buttons";

// One question and its answer: the Trusted badge when a curator's trusted
// query answered it, the explanation, the SQL in a collapsed disclosure
// with a copy button (every answer shows its SQL), then the rows and chart
// run as the asker, and thumbs up or down.

const STATE_LABEL: Record<QaStatusState, string> = {
  matching: "Looking for a trusted query...",
  grounding: "Reading the space's tables...",
  generating: "Writing SQL...",
};

function SqlDisclosure({ sql }: { sql: string }) {
  return (
    <details className="group rounded-md border border-border bg-background">
      <summary className="flex cursor-pointer list-none items-center gap-1.5 px-2.5 py-1.5 text-xs font-medium text-foreground select-none">
        <ChevronRight aria-hidden className="size-3.5 text-muted transition-transform group-open:rotate-90" />
        SQL
      </summary>
      <div className="relative border-t border-border">
        <pre className="overflow-x-auto px-3 py-2 pr-10 font-mono text-xs whitespace-pre-wrap text-ink">{sql}</pre>
        <div className="absolute top-1.5 right-1.5">
          <CopyButton value={sql} label="Copy SQL" />
        </div>
      </div>
    </details>
  );
}

type Props = {
  answer: Answer;
  spaceId: string;
  conversationId: string | null;
  canRate: boolean;
  onRated: (messageId: string, feedback: QaFeedback | null) => void;
};

export function AnswerCard({ answer, spaceId, conversationId, canRate, onRated }: Props) {
  const grounding = answer.context?.grounding;
  return (
    <article aria-label={`Answer to ${answer.question}`} className="flex flex-col gap-3">
      <div className="ml-auto max-w-[85%] rounded-lg bg-subtle px-3 py-2 text-body whitespace-pre-wrap text-ink">{answer.question}</div>
      <div className="flex flex-col gap-3 rounded-lg border border-border bg-surface p-3 shadow-xs">
        {answer.streaming ? (
          <p role="status" className="animate-pulse text-xs text-muted">
            {answer.state ? STATE_LABEL[answer.state] : "Sending..."}
          </p>
        ) : null}
        {answer.trusted || answer.tablesUsed.length > 0 ? (
          <div className="flex flex-wrap items-center gap-1.5">
            {answer.trusted ? (
              <Chip size="sm" tone="soft" icon={BadgeCheck} title={answer.trustedQuestion ? `Trusted query: ${answer.trustedQuestion}` : "A curator's trusted query"}>
                Trusted
              </Chip>
            ) : null}
            {answer.tablesUsed.map((t) => (
              <Chip key={t} size="sm" tone="outline" mono>
                {t}
              </Chip>
            ))}
          </div>
        ) : null}
        {answer.trusted && answer.trustedQuestion ? <p className="text-xs text-muted">Answered with the trusted query for &ldquo;{answer.trustedQuestion}&rdquo;.</p> : null}
        {grounding === "partial" || grounding === "unavailable" ? (
          <p role="note" className="text-xs text-muted">
            {grounding === "partial" ? "Some of the space's data is not visible to you, so it was left out of this answer." : "The space's table descriptions could not be read for you; the answer may be less precise."}
          </p>
        ) : null}
        {answer.explanation ? <p className="text-body whitespace-pre-wrap text-foreground">{answer.explanation}</p> : null}
        {answer.error ? (
          <EmptyState
            kind={answer.error.error_code === "PERMISSION_DENIED" ? "no-permission" : "error"}
            compact
            title={answer.error.error_code === "PERMISSION_DENIED" ? "You cannot get this answer" : "No answer"}
            description={answer.error.message}
          />
        ) : null}
        {!answer.streaming && !answer.error && answer.status === "no_sql" && !answer.explanation ? <p className="text-body text-muted">The space could not answer this with SQL. Try rephrasing the question.</p> : null}
        {answer.parameters.length > 0 ? (
          <div className="flex flex-wrap items-center gap-1.5 text-xs text-muted">
            Parameters:
            {answer.parameters.map((p) => (
              <Chip key={p.name} size="sm" tone="outline" mono>
                {`${p.name} = ${p.default ?? "null"}`}
              </Chip>
            ))}
          </div>
        ) : null}
        {answer.sql ? <SqlDisclosure sql={answer.sql} /> : null}
        <AnswerResult answer={answer} />
        {canRate && answer.messageId && conversationId && !answer.streaming ? (
          <FeedbackButtons
            key={answer.messageId}
            spaceId={spaceId}
            conversationId={conversationId}
            messageId={answer.messageId}
            feedback={answer.feedback}
            onRated={(feedback) => onRated(answer.messageId!, feedback)}
          />
        ) : null}
      </div>
    </article>
  );
}
