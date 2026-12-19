"use client";

import { ThumbsDown, ThumbsUp } from "lucide-react";
import { useState } from "react";
import { Button, Card, Dialog } from "@/components/kit";
import type { ServingEndpoint } from "@/lib/api/endpoints/ai";
import { AgentChat } from "../agents/agent-chat";
import type { AgentTurn } from "../agents/use-agent-chat";
import { isLabelable } from "./label";
import { LabelForm } from "./label-form";

type Rating = { turn: AgentTurn; rating: "up" | "down" };

/**
 * The review app's chat: talk to the agent as the reviewer; each answer
 * with a trace id can be rated like a queued run (same label form).
 */
export function ChatTab({ endpoint, canQuery }: { endpoint: ServingEndpoint; canQuery: boolean }) {
  const [rating, setRating] = useState<Rating | null>(null);
  const recording = endpoint.config.inference_table?.enabled === true;

  const actions = (turn: AgentTurn) =>
    isLabelable(turn.traceId) && recording ? (
      <span className="inline-flex items-center gap-1">
        <Button size="xs" variant="ghost" icon={ThumbsUp} aria-label="Rate this answer good" onClick={() => setRating({ turn, rating: "up" })}>
          Good
        </Button>
        <Button size="xs" variant="ghost" icon={ThumbsDown} aria-label="Rate this answer bad" onClick={() => setRating({ turn, rating: "down" })}>
          Bad
        </Button>
      </span>
    ) : (
      <span>Rating needs the endpoint&apos;s inference table (traces and labels are kept there).</span>
    );

  return (
    <Card title={`Chat with ${endpoint.name}`} description="Runs go through the AI gateway as you; each one becomes a trace of the endpoint that you can rate here or later in the queue.">
      <AgentChat endpoint={endpoint.name} canQuery={canQuery} answerActions={actions} />
      <Dialog
        open={rating !== null}
        onOpenChange={(open) => (open ? null : setRating(null))}
        title="Label this answer"
        description={rating?.turn.traceId ? <span className="font-mono text-xs break-all">{rating.turn.traceId}</span> : null}
        size="lg"
      >
        {rating && rating.turn.traceId ? (
          <LabelForm
            key={`${rating.turn.id}-${rating.rating}`}
            endpoint={endpoint.name}
            traceId={rating.turn.traceId}
            exchange={{ request: rating.turn.question ?? null, response: rating.turn.content || null }}
            canQuery={canQuery}
            initialRating={rating.rating}
            onSaved={() => setRating(null)}
          />
        ) : null}
      </Dialog>
    </Card>
  );
}
