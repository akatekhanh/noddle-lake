"use client";

import { MessagesSquare, Share2, Trash2 } from "lucide-react";
import { useRouter } from "next/navigation";
import { useCallback, useState } from "react";
import { Chip, ConfirmDialog, EmptyState, ErrorBanner, PageBody, PageHeader, SkeletonRows, TabPanel, Tabs, useRecordRecent, type TabItem } from "@/components/kit";
import { GatedButton, PrincipalChip, RelativeTime } from "@/components/patterns";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import { isApiError } from "@/lib/api/errors";
import { useSession } from "@/lib/session/session-context";
import { useUrlState } from "@/lib/url-state";
import type { QaSpace } from "../api";
import { ChatView } from "../chat/chat-view";
import { useQaChat } from "../chat/use-qa-chat";
import { AssetsEditor } from "../curate/assets-editor";
import { BenchmarksTab } from "../curate/benchmarks-tab";
import { DataTab, SamplesTab } from "../curate/data-tab";
import { FeedbackTab } from "../curate/feedback-tab";
import { InstructionsTab } from "../curate/instructions-tab";
import { SaveBar } from "../curate/save-bar";
import { abilities, callerLevel, needs } from "../model";
import { useDeleteQaSpace, useQaSpace } from "../queries";
import { ShareDialog } from "./share-dialog";
import { useSpaceDraft } from "./use-draft";

type Tab = "chat" | "data" | "instructions" | "samples" | "benchmarks" | "feedback";
const CURATOR_TABS: TabItem[] = [
  { value: "chat", label: "Chat" },
  { value: "data", label: "Data" },
  { value: "instructions", label: "Instructions & trusted queries" },
  { value: "samples", label: "Sample questions" },
  { value: "benchmarks", label: "Benchmarks" },
  { value: "feedback", label: "Feedback" },
];
const ASKER_TABS: TabItem[] = [
  { value: "chat", label: "Chat" },
  { value: "data", label: "Data" },
];

/**
 * /w/<workspace>/qa/<id>: the chat for every CAN_VIEW holder (asking from
 * CAN_RUN), and the curator tabs from CAN_EDIT (curation_visible). Share
 * and Delete need CAN_MANAGE; each is disabled with the reason below it.
 */
export function SpacePage({ id }: { id: string }) {
  const q = useQaSpace(id);
  if (q.isPending) {
    return (
      <PageBody>
        <SkeletonRows rows={6} />
      </PageBody>
    );
  }
  if (q.error || !q.data) {
    const missing = isApiError(q.error) && (q.error.code === "NOT_FOUND" || q.error.code === "PERMISSION_DENIED");
    return (
      <PageBody>
        {missing ? (
          <EmptyState kind="no-permission" title="Q&A space not found" description="It does not exist, or it was not shared with you (CAN_VIEW)." />
        ) : (
          <ErrorBanner error={q.error} onRetry={() => void q.refetch()} />
        )}
      </PageBody>
    );
  }
  return <Space space={q.data} />;
}

function Space({ space }: { space: QaSpace }) {
  const { root } = useWorkspaceRoute();
  const router = useRouter();
  const { principal } = useSession();
  const { get, patch } = useUrlState();
  const draft = useSpaceDraft(space);
  const openConversation = useCallback((c: string) => patch({ c }, "replace"), [patch]);
  const chat = useQaChat(space.id, get("c"), openConversation);
  const remove = useDeleteQaSpace();
  const [sharing, setSharing] = useState(false);
  const [deleting, setDeleting] = useState(false);
  useRecordRecent({ href: `${root}/qa/${space.id}`, label: space.definition.title, kind: "Q&A space" });
  const level = callerLevel(space, principal);
  const can = abilities(level);
  const curate = can.curate && space.curation_visible;
  const items = curate ? CURATOR_TABS : ASKER_TABS;
  const asked = (get("tab") ?? "chat") as Tab;
  const tab: Tab = items.some((t) => t.value === asked) ? asked : "chat";
  const def = space.definition;

  const actions = (
    <div className="flex items-center gap-2">
      <GatedButton allowed={can.share} reason={needs("CAN_MANAGE", "Sharing")} icon={Share2} onClick={() => setSharing(true)}>
        Share
      </GatedButton>
      <GatedButton allowed={can.remove} reason={needs("CAN_MANAGE", "Deleting")} variant="ghost" icon={Trash2} onClick={() => setDeleting(true)}>
        Delete
      </GatedButton>
    </div>
  );
  const facts = [
    { label: "Owner", value: <PrincipalChip name={space.owner} /> },
    { label: "Assets", value: String(def.assets?.length ?? 0) },
    { label: "Updated", value: <RelativeTime ms={space.updated_at} /> },
  ];

  return (
    <PageBody>
      <PageHeader
        icon={MessagesSquare}
        title={def.title}
        breadcrumbs={[{ label: "Q&A spaces", href: `${root}/qa` }, { label: def.title }]}
        description={def.description ?? undefined}
        badges={level ? <Chip size="sm" tone="outline" mono>{level}</Chip> : null}
        facts={facts}
        actions={actions}
      />
      <Tabs aria-label="Space" size="sm" value={tab} onValueChange={(v) => patch({ tab: v === "chat" ? null : v }, "push")} items={items}>
        <TabPanel value="chat">
          <ChatView space={space} level={level} chat={chat} />
        </TabPanel>
        <TabPanel value="data">
          {curate ? <DataTab draft={draft} /> : <AssetsEditor assets={def.assets ?? []} onChange={() => undefined} readOnly />}
        </TabPanel>
        {curate ? (
          <>
            <TabPanel value="instructions">
              <InstructionsTab draft={draft} />
            </TabPanel>
            <TabPanel value="samples">
              <SamplesTab draft={draft} />
            </TabPanel>
            <TabPanel value="benchmarks">
              <BenchmarksTab space={space} draft={draft} />
            </TabPanel>
            <TabPanel value="feedback">
              <FeedbackTab spaceId={space.id} />
            </TabPanel>
          </>
        ) : null}
      </Tabs>
      {curate && tab !== "chat" && tab !== "feedback" ? <SaveBar draft={draft} /> : null}
      <ShareDialog open={sharing} onOpenChange={setSharing} id={space.id} title={def.title} />
      <ConfirmDialog
        open={deleting}
        onOpenChange={setDeleting}
        title={`Delete ${def.title}?`}
        description="The space and its sharing are deleted. Its conversations can no longer be opened. This cannot be undone."
        confirmLabel="Delete space"
        tone="destructive"
        pending={remove.isPending}
        error={remove.error}
        onConfirm={() => remove.mutate(space.id, { onSuccess: () => router.push(`${root}/qa`) })}
      />
    </PageBody>
  );
}
