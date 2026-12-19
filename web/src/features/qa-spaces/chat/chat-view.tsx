"use client";

import { MessageSquarePlus, Send, Square } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { Button, cn, EmptyState, ErrorBanner, SkeletonRows, Textarea } from "@/components/kit";
import { RelativeTime } from "@/components/patterns";
import { useServingEndpoints } from "@/features/ai/queries";
import { useUrlState } from "@/lib/url-state";
import type { QaLevel, QaSpace } from "../api";
import { mergeAnswers } from "../events";
import { askBlock, atLeast, refusalCue } from "../model";
import { useChatDefault, useQaConversation, useQaConversations } from "../queries";
import { DEFAULT_ANSWER_ROWS } from "../run-sql";
import { AnswerCard } from "./answer-card";
import type { QaChat } from "./use-qa-chat";

// The space's chat: the caller's conversations on the left (?c= opens one),
// the answers in the middle, sample questions as chips and the question
// box below. Asking needs CAN_RUN on the space and CAN_QUERY on its chat
// endpoint; the box is disabled with the reason when that is known, and a
// refusal from the gateway is shown as the same cue, never a raw error.

function Conversations({ spaceId, current, onOpen, enabled }: { spaceId: string; current: string | null; onOpen: (id: string | null) => void; enabled: boolean }) {
  const list = useQaConversations(spaceId, enabled);
  return (
    <nav aria-label="Conversations" className="flex min-h-0 flex-col gap-2">
      <Button size="sm" icon={MessageSquarePlus} onClick={() => onOpen(null)} disabled={!enabled}>
        New conversation
      </Button>
      {!enabled ? null : list.isPending ? (
        <SkeletonRows rows={3} />
      ) : list.error ? (
        <p className="text-xs text-muted">Your conversations could not be loaded.</p>
      ) : (list.data ?? []).length === 0 ? (
        <p className="text-xs text-muted">No conversations yet.</p>
      ) : (
        <ul className="flex flex-col gap-0.5">
          {list.data!.map((c) => (
            <li key={c.id}>
              <button
                type="button"
                aria-current={c.id === current ? "page" : undefined}
                onClick={() => onOpen(c.id)}
                className={cn("flex w-full flex-col items-start rounded-md px-2 py-1.5 text-left hover:bg-subtle", c.id === current && "bg-subtle")}
              >
                <span className="line-clamp-2 text-xs font-medium break-words text-ink">{c.title || "Untitled"}</span>
                <RelativeTime ms={c.updated_at} className="text-2xs text-muted" />
              </button>
            </li>
          ))}
        </ul>
      )}
    </nav>
  );
}

function Cue({ title, detail, onDismiss }: { title: string; detail: string; onDismiss?: () => void }) {
  return (
    <div role="note" className="flex items-start gap-2 rounded-md border border-border bg-subtle px-3 py-2 text-xs text-foreground">
      <div className="min-w-0 flex-1">
        <p className="font-medium text-ink">{title}</p>
        <p>{detail}</p>
      </div>
      {onDismiss ? (
        <Button size="xs" variant="ghost" onClick={onDismiss}>
          Dismiss
        </Button>
      ) : null}
    </div>
  );
}

/** `chat` lives with the page (use-qa-chat.ts) so an answer keeps streaming while another tab is open. */
export function ChatView({ space, level, chat }: { space: QaSpace; level: QaLevel | null; chat: QaChat }) {
  const { get, patch } = useUrlState();
  const conversationId = get("c");
  const canAsk = atLeast(level, "CAN_RUN");
  const def = space.definition;
  const endpoints = useServingEndpoints();
  const chatDefault = useChatDefault(canAsk && !def.chat_endpoint);
  const loaded = useQaConversation(space.id, canAsk ? conversationId : null);
  const open = (id: string | null) => patch({ c: id }, "push");
  const [draft, setDraft] = useState("");
  const bottom = useRef<HTMLDivElement>(null);

  const endpoint = def.chat_endpoint ?? (chatDefault.isSuccess ? chatDefault.data : undefined);
  const block = askBlock({ level, endpoint, defaultKnown: !def.chat_endpoint && chatDefault.isSuccess, endpoints: endpoints.isSuccess ? endpoints.data : undefined });

  const fetch = { warehouseId: def.warehouse_id ?? null, maxRows: DEFAULT_ANSWER_ROWS };
  const answers = mergeAnswers(loaded.data?.id === conversationId ? (loaded.data?.messages ?? []) : [], chat.live, fetch);
  const count = answers.length;
  useEffect(() => {
    bottom.current?.scrollIntoView?.({ block: "end" });
  }, [count]);

  const send = (text: string) => {
    if (block || chat.asking || !text.trim()) return;
    setDraft("");
    void chat.ask(text);
  };
  const samples = def.sample_questions ?? [];
  const refusal = chat.refusal ? refusalCue(chat.refusal) : null;

  return (
    <div className="grid min-h-[60vh] gap-4 md:grid-cols-[220px_minmax(0,1fr)]">
      <Conversations spaceId={space.id} current={conversationId} onOpen={open} enabled={canAsk} />
      <section aria-label="Chat" className="flex min-w-0 flex-col gap-4">
        {conversationId && loaded.isPending && canAsk ? <SkeletonRows rows={4} /> : null}
        {conversationId && loaded.error ? <ErrorBanner error={loaded.error} onRetry={() => void loaded.refetch()} /> : null}
        {count === 0 && !(conversationId && loaded.isPending && canAsk) ? (
          <EmptyState
            kind="no-data"
            compact
            title={def.title}
            description={def.description || "Ask a question about this space's data. Every answer shows its SQL, run with your own access."}
          />
        ) : null}
        {answers.map((a) => (
          <AnswerCard key={a.key} answer={a} spaceId={space.id} conversationId={conversationId} canRate={canAsk} onRated={chat.setFeedback} />
        ))}
        <div ref={bottom} />
        {refusal ? <Cue title={refusal.title} detail={refusal.detail} onDismiss={chat.dismissRefusal} /> : null}
        {block ? <Cue title="Asking is not available" detail={block} /> : null}
        {samples.length > 0 && count === 0 ? (
          <div className="flex flex-wrap gap-1.5" aria-label="Sample questions">
            {samples.map((q) => (
              <button
                key={q}
                type="button"
                disabled={Boolean(block) || chat.asking}
                onClick={() => send(q)}
                className="rounded-full border border-border bg-surface px-3 py-1 text-xs text-foreground hover:bg-subtle disabled:cursor-not-allowed disabled:opacity-50"
              >
                {q}
              </button>
            ))}
          </div>
        ) : null}
        <form
          className="flex items-end gap-2"
          onSubmit={(e) => {
            e.preventDefault();
            send(draft);
          }}
        >
          <Textarea
            aria-label="Question"
            rows={2}
            maxLength={4000}
            className="flex-1"
            placeholder={block ? "Asking is not available" : "Ask a question about this data"}
            disabled={Boolean(block)}
            title={block ?? undefined}
            value={draft}
            onChange={(e) => setDraft(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter" && !e.shiftKey) {
                e.preventDefault();
                send(draft);
              }
            }}
          />
          {chat.asking ? (
            <Button type="button" icon={Square} onClick={chat.stop}>
              Stop
            </Button>
          ) : (
            <Button type="submit" variant="primary" icon={Send} disabled={Boolean(block) || draft.trim() === ""}>
              Ask
            </Button>
          )}
        </form>
      </section>
    </div>
  );
}
