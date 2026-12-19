"use client";

import * as RadixDialog from "@radix-ui/react-dialog";
import { Maximize2, Minimize2, X } from "lucide-react";
import { useState, type ReactNode } from "react";
import { Button } from "./button";
import { cn } from "./cn";
import { IconTile, type IconLike } from "./icon-tile";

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
  /** Panel width when not expanded: md 576px (default), lg 768px, xl 960px. */
  width?: "md" | "lg" | "xl";
  /** Inline after the title: a StatusPill, chips. */
  badges?: ReactNode;
  /** Under the title row: a FactsStrip or Breadcrumbs. */
  meta?: ReactNode;
  /** Icon in a tile before the title: a lucide icon or an element such as an ObjectIcon. */
  icon?: IconLike;
};

const WIDTH = { md: "max-w-xl", lg: "max-w-3xl", xl: "max-w-5xl" };

/**
 * Right-side panel for read-heavy detail and editors (conventions.md UI
 * principles). Built on Radix Dialog, whose layer stack makes Escape close
 * only the top-most panel or dialog when they are nested.
 */
export function SlideOver({
  open,
  onOpenChange,
  title,
  subtitle,
  actions,
  footer,
  children,
  expandable = false,
  dirty = false,
  width = "md",
  badges,
  meta,
  icon,
}: Props) {
  const [expanded, setExpanded] = useState(false);
  return (
    <RadixDialog.Root open={open} onOpenChange={onOpenChange}>
      <RadixDialog.Portal>
        <RadixDialog.Overlay className="fixed inset-0 z-40 bg-ink/30 motion-safe:animate-fade-in" />
        <RadixDialog.Content
          onInteractOutside={(event) => {
            if (dirty) event.preventDefault();
          }}
          data-expanded={expanded || undefined}
          className={cn(
            "fixed inset-y-0 right-0 z-50 flex w-full flex-col border-l border-border bg-surface shadow-panel focus:outline-none motion-safe:animate-slide-in",
            expanded ? "max-w-full" : WIDTH[width],
          )}
        >
          <div className="flex items-start justify-between gap-3 border-b border-border px-4 py-3 sm:px-5">
            <div className="flex min-w-0 items-start gap-3">
              {icon ? <IconTile icon={icon} size="md" tone="surface" /> : null}
              <div className="min-w-0">
                <div className="flex min-w-0 flex-wrap items-center gap-x-2 gap-y-1">
                  <RadixDialog.Title className="text-[15px] leading-7 font-semibold tracking-tight break-words text-ink">{title}</RadixDialog.Title>
                  {badges}
                </div>
                <RadixDialog.Description className={subtitle ? "text-xs text-muted" : "sr-only"}>
                  {subtitle ?? title}
                </RadixDialog.Description>
                {meta ? <div className="mt-1.5">{meta}</div> : null}
              </div>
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
                <Button variant="ghost" size="sm" iconOnly icon={X} aria-label="Close panel" tooltip={false} />
              </RadixDialog.Close>
            </div>
          </div>
          <div className="min-h-0 flex-1 overflow-y-auto px-4 py-4 sm:px-5">{children}</div>
          {footer ? <div className="flex items-center justify-end gap-2 border-t border-border bg-background px-4 py-3 sm:px-5">{footer}</div> : null}
        </RadixDialog.Content>
      </RadixDialog.Portal>
    </RadixDialog.Root>
  );
}
