"use client";

import * as RadixDialog from "@radix-ui/react-dialog";
import { X } from "lucide-react";
import type { ReactNode } from "react";
import { Button } from "./button";
import { cn } from "./cn";
import { IconTile, type IconLike } from "./icon-tile";

type Props = {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  title: string;
  description?: ReactNode;
  children?: ReactNode;
  footer?: ReactNode;
  /** False while a form holds unsaved input: outside clicks then do not close it. */
  dismissible?: boolean;
  /** sm 384px, md 448px (default), lg 640px (wider forms, pickers). */
  size?: "sm" | "md" | "lg";
  /** Icon in a tile before the title (e.g. the kind of object being created). */
  icon?: IconLike;
  /** Muted note at the left of the footer (e.g. "Owned by you"). */
  footerNote?: ReactNode;
};

const SIZE = { sm: "max-w-sm", md: "max-w-md", lg: "max-w-2xl" };

/** Centered modal for short, focused tasks: create, grant, confirm. */
export function Dialog({ open, onOpenChange, title, description, children, footer, dismissible = true, size = "md", icon, footerNote }: Props) {
  return (
    <RadixDialog.Root open={open} onOpenChange={onOpenChange}>
      <RadixDialog.Portal>
        <RadixDialog.Overlay className="fixed inset-0 z-40 bg-ink/40 motion-safe:animate-fade-in" />
        <RadixDialog.Content
          onInteractOutside={(event) => {
            if (!dismissible) event.preventDefault();
          }}
          className={cn(
            "fixed top-1/2 left-1/2 z-50 flex max-h-[85dvh] w-[calc(100vw-2rem)] -translate-x-1/2 -translate-y-1/2 flex-col overflow-hidden rounded-xl border border-border bg-surface shadow-panel focus:outline-none",
            SIZE[size],
          )}
        >
          <div className="flex items-start justify-between gap-3 border-b border-border px-4 py-3">
            <div className="flex min-w-0 items-start gap-3">
              {icon ? <IconTile icon={icon} size="md" tone="surface" /> : null}
              <div className="min-w-0">
                <RadixDialog.Title className="text-[15px] leading-6 font-semibold tracking-tight text-ink">{title}</RadixDialog.Title>
                {description ? (
                  <RadixDialog.Description className="mt-0.5 text-xs text-muted">{description}</RadixDialog.Description>
                ) : (
                  <RadixDialog.Description className="sr-only">{title}</RadixDialog.Description>
                )}
              </div>
            </div>
            <RadixDialog.Close asChild>
              <Button variant="ghost" size="sm" iconOnly icon={X} aria-label="Close" tooltip={false} />
            </RadixDialog.Close>
          </div>
          {children ? <div className="overflow-y-auto px-4 py-4">{children}</div> : null}
          {footer ? (
            <div className="flex items-center justify-end gap-2 border-t border-border bg-background px-4 py-3">
              {footerNote ? <div className="mr-auto min-w-0 truncate text-xs text-muted">{footerNote}</div> : null}
              {footer}
            </div>
          ) : null}
        </RadixDialog.Content>
      </RadixDialog.Portal>
    </RadixDialog.Root>
  );
}
