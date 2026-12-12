"use client";

import * as RadixDialog from "@radix-ui/react-dialog";
import { PanelLeft, X } from "lucide-react";
import type { ReactNode } from "react";
import { Button } from "@/components/kit";

type Props = { open: boolean; onOpenChange: (open: boolean) => void; title: string; children: ReactNode };

/** Below md the catalog tree opens in a sheet from the left, behind a "Browse catalog" button. */
export function TreeSheet({ open, onOpenChange, title, children }: Props) {
  return (
    <RadixDialog.Root open={open} onOpenChange={onOpenChange}>
      <RadixDialog.Trigger asChild>
        <Button size="sm" icon={PanelLeft}>
          Browse catalog
        </Button>
      </RadixDialog.Trigger>
      <RadixDialog.Portal>
        <RadixDialog.Overlay className="fixed inset-0 z-40 bg-ink/30" />
        <RadixDialog.Content className="fixed inset-y-0 left-0 z-50 flex w-80 max-w-[90vw] flex-col border-r border-border bg-surface focus:outline-none">
          <div className="flex items-center justify-between px-3 pt-3">
            <RadixDialog.Title className="text-[13px] font-semibold text-ink">{title}</RadixDialog.Title>
            <RadixDialog.Close asChild>
              <Button variant="ghost" size="sm" iconOnly icon={X} aria-label="Close catalog" />
            </RadixDialog.Close>
          </div>
          <RadixDialog.Description className="sr-only">Catalogs, schemas and their tables</RadixDialog.Description>
          <div className="min-h-0 flex-1 overflow-y-auto">{children}</div>
        </RadixDialog.Content>
      </RadixDialog.Portal>
    </RadixDialog.Root>
  );
}
