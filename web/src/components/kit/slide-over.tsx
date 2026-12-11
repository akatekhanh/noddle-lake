"use client";

import * as RadixDialog from "@radix-ui/react-dialog";
import { Maximize2, Minimize2, X } from "lucide-react";
import { useState, type ReactNode } from "react";
import { Button } from "./button";
import { cn } from "./cn";

type Props = {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  title: string;
  subtitle?: ReactNode;
  /** Buttons shown in the header next to expand/close. */
  actions?: ReactNode;
  footer?: ReactNode;
  children: ReactNode;
  /** Shows an expand-to-full-width toggle. */
  expandable?: boolean;
  /** True while the panel holds unsaved input: outside clicks then do not close it. */
  dirty?: boolean;
};

/**
 * Right-side panel for read-heavy detail and editors (conventions.md UI
 * principles). Built on Radix Dialog, whose layer stack makes Escape close
 * only the top-most panel or dialog when they are nested.
 */
export function SlideOver({ open, onOpenChange, title, subtitle, actions, footer, children, expandable = false, dirty = false }: Props) {
  const [expanded, setExpanded] = useState(false);
  return (
    <RadixDialog.Root open={open} onOpenChange={onOpenChange}>
      <RadixDialog.Portal>
        <RadixDialog.Overlay className="fixed inset-0 z-40 bg-ink/30" />
        <RadixDialog.Content
          onInteractOutside={(event) => {
            if (dirty) event.preventDefault();
          }}
          data-expanded={expanded || undefined}
          className={cn(
            "fixed inset-y-0 right-0 z-50 flex w-full flex-col border-l border-parchment bg-background shadow-panel focus:outline-none",
            expanded ? "max-w-full" : "max-w-xl",
          )}
        >
          <div className="flex items-start justify-between gap-3 border-b border-parchment px-4 py-3">
            <div className="min-w-0">
              <RadixDialog.Title className="text-sm font-semibold break-words text-ink">{title}</RadixDialog.Title>
              <RadixDialog.Description className={subtitle ? "mt-0.5 text-xs text-muted" : "sr-only"}>
                {subtitle ?? title}
              </RadixDialog.Description>
            </div>
            <div className="flex shrink-0 items-center gap-1">
              {actions}
              {expandable ? (
                <Button
                  variant="ghost"
                  size="sm"
                  iconOnly
                  icon={expanded ? Minimize2 : Maximize2}
                  aria-label={expanded ? "Collapse panel" : "Expand panel"}
                  aria-pressed={expanded}
                  onClick={() => setExpanded((value) => !value)}
                  className="hidden sm:inline-flex"
                />
              ) : null}
              <RadixDialog.Close asChild>
                <Button variant="ghost" size="sm" iconOnly icon={X} aria-label="Close panel" />
              </RadixDialog.Close>
            </div>
          </div>
          <div className="min-h-0 flex-1 overflow-y-auto px-4 py-4">{children}</div>
          {footer ? <div className="flex justify-end gap-2 border-t border-parchment px-4 py-3">{footer}</div> : null}
        </RadixDialog.Content>
      </RadixDialog.Portal>
    </RadixDialog.Root>
  );
}
