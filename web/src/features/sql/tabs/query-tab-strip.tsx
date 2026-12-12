"use client";

import { Loader2, Plus, X } from "lucide-react";
import { Button, cn } from "@/components/kit";
import type { QueryTab } from "./query-tabs-store";

type Props = {
  tabs: QueryTab[];
  active: string;
  running: (id: string) => boolean;
  onSelect: (id: string) => void;
  onClose: (id: string) => void;
  onAdd: () => void;
};

/** Query tabs above the editor: switch, close, add. Their text survives reloads. */
export function QueryTabStrip({ tabs, active, running, onSelect, onClose, onAdd }: Props) {
  return (
    <div className="flex items-end gap-1 border-b border-border">
      <div role="tablist" aria-label="Query tabs" className="flex min-w-0 gap-1 overflow-x-auto">
        {tabs.map((tab) => {
          const selected = tab.id === active;
          return (
            <div
              key={tab.id}
              className={cn(
                "-mb-px flex h-8 shrink-0 items-center gap-1 border-b-2 pr-1 pl-2 text-[13px]",
                selected ? "border-accent font-medium text-ink" : "border-transparent text-muted hover:text-foreground",
              )}
            >
              <button type="button" role="tab" aria-selected={selected} onClick={() => onSelect(tab.id)} className="flex items-center gap-1.5 whitespace-nowrap">
                {running(tab.id) ? <Loader2 aria-label="Running" className="size-3 animate-spin text-ink" /> : null}
                {tab.title}
              </button>
              {tabs.length > 1 ? (
                <button type="button" aria-label={`Close ${tab.title}`} onClick={() => onClose(tab.id)} className="rounded p-0.5 hover:bg-subtle">
                  <X aria-hidden className="size-3 text-ink/70" />
                </button>
              ) : null}
            </div>
          );
        })}
      </div>
      <Button size="sm" variant="ghost" iconOnly icon={Plus} aria-label="New query tab" onClick={onAdd} className="mb-0.5" />
    </div>
  );
}
