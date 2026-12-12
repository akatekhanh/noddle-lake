"use client";

import { AlertTriangle, Info, Wrench, X, type LucideIcon } from "lucide-react";
import { useState } from "react";
import type { NoticeKind } from "@/lib/api/endpoints/platform-ops";
import { formatTimestamp } from "@/lib/format";
import { useActiveNotices } from "./queries";

// Platform notices (business-spec platform_operations.notices), shown in the
// account and workspace consoles above the page. A failed call shows
// nothing: a banner is never worth an error. Dismissing hides a notice for
// this page view only.

const ICON: Record<NoticeKind, LucideIcon> = { announcement: Info, maintenance: Wrench, incident: AlertTriangle };

export function NoticeBanner() {
  const notices = useActiveNotices();
  const [hidden, setHidden] = useState<string[]>([]);
  const shown = (notices.data ?? []).filter((n) => !hidden.includes(n.id));
  if (shown.length === 0) return null;
  return (
    <div className="flex flex-col gap-2 px-4 pt-3 sm:px-6">
      {shown.map((n) => {
        const Icon = ICON[n.kind];
        return (
          <div
            key={n.id}
            role={n.kind === "incident" ? "alert" : "status"}
            className={
              n.kind === "incident"
                ? "flex items-start gap-2 rounded-md border border-destructive/40 bg-destructive/5 px-3 py-2"
                : "flex items-start gap-2 rounded-md border border-border bg-surface px-3 py-2"
            }
          >
            <Icon aria-hidden className={n.kind === "incident" ? "mt-0.5 size-4 shrink-0 text-destructive" : "mt-0.5 size-4 shrink-0 text-ink"} />
            <div className="min-w-0 flex-1">
              <p className="text-[13px] font-medium text-ink">{n.title}</p>
              {n.body ? <p className="text-xs break-words text-muted">{n.body}</p> : null}
              {n.ends_at ? <p className="text-[11px] text-muted">Until {formatTimestamp(n.ends_at)}</p> : null}
            </div>
            <button type="button" aria-label="Dismiss notice" className="rounded p-0.5 text-ink/60 hover:text-ink" onClick={() => setHidden((h) => [...h, n.id])}>
              <X aria-hidden className="size-4" />
            </button>
          </div>
        );
      })}
    </div>
  );
}
