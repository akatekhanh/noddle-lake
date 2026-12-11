"use client";

import * as RadixDialog from "@radix-ui/react-dialog";
import { X } from "lucide-react";
import type { ReactNode } from "react";
import { Button } from "./button";

type Props = {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  title: string;
  description?: ReactNode;
  children?: ReactNode;
  footer?: ReactNode;
  /** False while a form holds unsaved input: outside clicks then do not close it. */
  dismissible?: boolean;
};

/** Centered modal for short, focused tasks: create, grant, confirm. */
export function Dialog({ open, onOpenChange, title, description, children, footer, dismissible = true }: Props) {
  return (
    <RadixDialog.Root open={open} onOpenChange={onOpenChange}>
      <RadixDialog.Portal>
        <RadixDialog.Overlay className="fixed inset-0 z-40 bg-ink/40" />
        <RadixDialog.Content
          onInteractOutside={(event) => {
            if (!dismissible) event.preventDefault();
          }}
          className="fixed top-1/2 left-1/2 z-50 flex max-h-[85dvh] w-[calc(100vw-2rem)] max-w-md -translate-x-1/2 -translate-y-1/2 flex-col rounded-lg border border-parchment bg-background shadow-panel focus:outline-none"
        >
          <div className="flex items-start justify-between gap-3 border-b border-parchment px-4 py-3">
            <div className="min-w-0">
              <RadixDialog.Title className="text-sm font-semibold text-ink">{title}</RadixDialog.Title>
              {description ? (
                <RadixDialog.Description className="mt-0.5 text-xs text-muted">{description}</RadixDialog.Description>
              ) : (
                <RadixDialog.Description className="sr-only">{title}</RadixDialog.Description>
              )}
            </div>
            <RadixDialog.Close asChild>
              <Button variant="ghost" size="sm" iconOnly icon={X} aria-label="Close" />
            </RadixDialog.Close>
          </div>
          {children ? <div className="overflow-y-auto px-4 py-3">{children}</div> : null}
          {footer ? <div className="flex justify-end gap-2 border-t border-parchment px-4 py-3">{footer}</div> : null}
        </RadixDialog.Content>
      </RadixDialog.Portal>
    </RadixDialog.Root>
  );
}
