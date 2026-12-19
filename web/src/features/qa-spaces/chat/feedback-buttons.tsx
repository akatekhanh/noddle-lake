"use client";

import { ThumbsDown, ThumbsUp } from "lucide-react";
import { useState } from "react";
import { Button, Textarea, useToast } from "@/components/kit";
import { describeError } from "@/lib/api/errors";
import type { QaFeedback } from "../api";
import { useRateQaMessage } from "../queries";

// Thumbs up or down on one answer (rateQaMessage), with an optional
// comment; a new rating replaces the earlier one. Kept with the
// conversation in the data plane, where curators read it.

type Props = { spaceId: string; conversationId: string; messageId: string; feedback: QaFeedback | null; onRated: (feedback: QaFeedback | null) => void };

export function FeedbackButtons({ spaceId, conversationId, messageId, feedback, onRated }: Props) {
  const rate = useRateQaMessage(spaceId);
  const { toast } = useToast();
  const [commenting, setCommenting] = useState(false);
  const [comment, setComment] = useState(feedback?.comment ?? "");
  const send = (rating: "up" | "down", text: string | null) =>
    rate.mutate(
      { conversationId, messageId, body: { rating, comment: text } },
      {
        onSuccess: (message) => {
          onRated(message.feedback ?? null);
          if (text !== null) setCommenting(false);
        },
        onError: (e) => toast({ title: "Could not send the rating.", description: describeError(e).detail, tone: "error" }),
      },
    );
  const pick = (rating: "up" | "down") => {
    send(rating, feedback?.comment ?? null);
    setCommenting(true);
  };
  return (
    <div className="flex flex-col gap-2">
      <div className="flex items-center gap-1">
        <span className="mr-1 text-xs text-muted">Was this right?</span>
        <Button size="xs" variant="ghost" iconOnly icon={ThumbsUp} aria-label="Good answer" aria-pressed={feedback?.rating === "up"} disabled={rate.isPending} onClick={() => pick("up")} />
        <Button size="xs" variant="ghost" iconOnly icon={ThumbsDown} aria-label="Bad answer" aria-pressed={feedback?.rating === "down"} disabled={rate.isPending} onClick={() => pick("down")} />
        {feedback && !commenting ? (
          <Button size="xs" variant="ghost" onClick={() => setCommenting(true)}>
            {feedback.comment ? "Edit comment" : "Add a comment"}
          </Button>
        ) : null}
      </div>
      {feedback?.comment && !commenting ? <p className="text-xs text-foreground italic">{feedback.comment}</p> : null}
      {commenting && feedback ? (
        <form
          className="flex flex-col gap-2"
          onSubmit={(e) => {
            e.preventDefault();
            send(feedback.rating, comment.trim() || null);
          }}
        >
          <Textarea aria-label="Comment on this answer" rows={2} maxLength={2000} placeholder="What was wrong or right? (optional)" value={comment} onChange={(e) => setComment(e.target.value)} />
          <div className="flex gap-2">
            <Button size="sm" type="submit" loading={rate.isPending}>
              Save comment
            </Button>
            <Button size="sm" variant="ghost" onClick={() => setCommenting(false)}>
              Cancel
            </Button>
          </div>
        </form>
      ) : null}
    </div>
  );
}
