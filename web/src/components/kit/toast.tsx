"use client";

import * as RadixToast from "@radix-ui/react-toast";
import { AlertTriangle, CheckCircle2, X } from "lucide-react";
import { createContext, useCallback, useContext, useMemo, useState, type ReactNode } from "react";

export type ToastInput = { title: string; description?: string; tone?: "default" | "error" };
type ToastItem = ToastInput & { id: number };

const ToastContext = createContext<((toast: ToastInput) => void) | null>(null);

let nextId = 1;

/**
 * At most this many toasts are on screen; a new one replaces the oldest.
 * On phones they are compact (title only, small padding) and span the
 * bottom edge, so they never cover the page.
 */
export const MAX_VISIBLE_TOASTS = 2;

/** Mount once near the root; then call useToast()({ title }) anywhere. */
export function ToastProvider({ children }: { children: ReactNode }) {
  const [items, setItems] = useState<ToastItem[]>([]);
  const push = useCallback((toast: ToastInput) => {
    const id = nextId++;
    setItems((current) => [...current.slice(-(MAX_VISIBLE_TOASTS - 1)), { ...toast, id }]);
  }, []);
  const remove = (id: number) => setItems((current) => current.filter((item) => item.id !== id));

  return (
    <ToastContext.Provider value={push}>
      <RadixToast.Provider swipeDirection="right" duration={5000}>
        {children}
        {items.map((item) => (
          <RadixToast.Root
            key={item.id}
            type={item.tone === "error" ? "foreground" : "background"}
            onOpenChange={(open) => {
              if (!open) remove(item.id);
            }}
            className="pointer-events-auto flex items-start gap-2 rounded-lg border border-parchment bg-background px-2.5 py-1.5 shadow-panel sm:px-3 sm:py-2.5"
          >
            {item.tone === "error" ? (
              <AlertTriangle aria-hidden className="mt-0.5 size-4 shrink-0 text-destructive" />
            ) : (
              <CheckCircle2 aria-hidden className="mt-0.5 size-4 shrink-0 text-ochre" />
            )}
            <div className="min-w-0 flex-1">
              <RadixToast.Title className="text-[13px] font-medium text-ink">{item.title}</RadixToast.Title>
              {item.description ? (
                <RadixToast.Description className="hidden text-xs text-muted sm:block">{item.description}</RadixToast.Description>
              ) : null}
            </div>
            <RadixToast.Close aria-label="Dismiss" className="rounded p-0.5 hover:bg-parchment">
              <X aria-hidden className="size-3.5 text-ink" />
            </RadixToast.Close>
          </RadixToast.Root>
        ))}
        <RadixToast.Viewport className="pointer-events-none fixed inset-x-0 bottom-0 z-[60] flex flex-col gap-1.5 p-2 pb-[max(0.5rem,env(safe-area-inset-bottom))] outline-none sm:left-auto sm:w-full sm:max-w-sm sm:gap-2 sm:p-4" />
      </RadixToast.Provider>
    </ToastContext.Provider>
  );
}

export function useToast() {
  const push = useContext(ToastContext);
  if (!push) throw new Error("useToast must be used inside <ToastProvider>");
  return useMemo(() => ({ toast: push }), [push]);
}
